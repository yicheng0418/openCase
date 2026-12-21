use opencase_core::{context::{self, Request},storage::{Command, Store, StoreError}, Axis, Issue};

fn main() {
    if let Err(err) = run() {
        eprintln!("Local workspace command failed: {err:?}");
        std::process::exit(1);
    }
}
fn run() -> Result<(), StoreError> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("Usage: opencase-local <database> <init-demo|list|show|purge|digest|graph> [case-id] [issue-id]");
        return Ok(());
    }
    let mut store = Store::open(&args[1])?;
    match args[2].as_str() {
        "init-demo" => {
            let v = store.create("DEMO-001", "Synthetic repair case")?;
            store.apply("DEMO-001", v.revision, Command::AddIssue(
                Issue::new("F1", "Was a notice issued?", "Synthetic notice verified", Axis::Fact, 1, 1)?))?;
            store.apply("DEMO-001", 2, Command::AddIssue(
                Issue::new("D1", "Was repair completed?", "Synthetic completion record verified", Axis::Disposition, 1, 1)?))?;
            println!("Created synthetic workspace case DEMO-001.");
        }
        "list" => for id in store.list_ids()? { println!("{id}"); },
        "purge" if args.len() == 4 => {
            // Revision metadata remains available even when content is quarantined.
            let rev = store.audit(&args[3])?.last().map(|a| a.revision).ok_or(StoreError::MissingCase)?;
            let v = store.apply(&args[3], rev, Command::PurgeExpired)?;
            println!("Retention cleanup complete; revision {}", v.revision);
        }
        "digest" if args.len() == 4 => {
            match context::query(&store, &args[3], Request::Digest) {
                Ok(r) => println!("{}", serde_json::to_string(&r)?),
                Err(_) => { eprintln!("Context unavailable"); std::process::exit(1); }
            }
        }
        "graph" if args.len() == 5 => {
            let result=(||{
                let cur=match context::query(&store,&args[3],Request::Digest).map_err(|_|())?{
                    context::Response::Digest{digest}=>digest.cursor,_=>return Err(())
                };
                let p=store.evidence_graph(&args[3],&args[4],&cur).map_err(|_|())?;
                serde_json::to_string(&p).map_err(|_|())
            })();
            match result{Ok(p)=>println!("{p}"),Err(())=>{eprintln!("Graph unavailable");std::process::exit(1);}}
        }
        "show" if args.len() == 4 => {
            let v = store.get(&args[3])?;
            println!("{} | revision {} | {:?}", v.case.title(), v.revision, v.case.lifecycle());
            for axis in [Axis::Fact, Axis::Disposition] {
                let p = v.case.progress(axis);
                println!("{axis:?}: {:?}% ({}/{}, unknown={})", p.percent(),
                    p.verified_weight, p.applicable_weight, p.unknown_count);
            }
            for i in v.case.issues() { println!("{} {:?} {}", i.id(), i.state(), i.question()); }
        }
        _ => eprintln!("Unknown command or missing case ID."),
    }
    Ok(())
}
