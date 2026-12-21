use opencase_core::{storage::{Store,Command,scheduler::{Status,Outcome,ScheduleError,DAY}},context::{self,Request,Response,Cursor},Issue,Axis,State};
fn cursor(s:&Store)->Cursor{
    match context::query(s,"C",Request::Digest).unwrap(){Response::Digest{digest}=>digest.cursor,_=>panic!()}
}
fn setup()->Store{
    let mut s=Store::open(":memory:").unwrap();s.create("C","fixture").unwrap();
    s.apply("C",1,Command::AddIssue(Issue::new("I","fixture","criterion",Axis::Fact,1,1).unwrap())).unwrap();s
}
#[test]
fn one_plan_and_explicit_opt_in(){
    let mut s=setup();let c=cursor(&s);let mut q=s.scheduler();
    assert!(matches!(q.create("S","C","I",&c,30,0,false),Err(ScheduleError::InvalidInput)));
    let t=q.create("S","C","I",&c,30,0,true).unwrap();
    assert_eq!(t.status,Status::Ready);assert_eq!(q.due().unwrap().len(),1);
    assert!(matches!(q.create("T","C","I",&c,7,0,true),Err(ScheduleError::Duplicate)));
}
#[test]
fn claim_and_no_result_schedule_next_cycle_without_case_change(){
    let mut s=setup();let c=cursor(&s);
    {let mut q=s.scheduler();let t=q.create("S","C","I",&c,30,0,true).unwrap();
        let a=q.claim("S",&t.cursor).unwrap();assert_eq!(a.attempts,1);assert_eq!(a.claim_case,Some(c.clone()));
        assert!(matches!(q.claim("S",&t.cursor),Err(ScheduleError::Stale)));
        assert!(q.due().unwrap().is_empty());
        let b=q.finish("S",&a.cursor,Outcome::NoPublicResult,true).unwrap();
        assert_eq!(b.status,Status::Ready);assert_eq!(b.attempts,0);
        assert_eq!(b.due_at,b.last_observed_at.unwrap()+30*DAY);assert!(q.due().unwrap().is_empty());
        assert!(matches!(q.claim("S",&b.cursor),Err(ScheduleError::NotDue)));}
    assert_eq!(cursor(&s),c);assert_eq!(s.get("C").unwrap().case.issues().next().unwrap().state(),State::Unknown);
}
#[test]
fn temporary_failure_backoff_and_access_block(){
    let mut s=setup();let c=cursor(&s);let mut q=s.scheduler();
    let t=q.create("S","C","I",&c,7,0,true).unwrap();let a=q.claim("S",&t.cursor).unwrap();
    let b=q.finish("S",&a.cursor,Outcome::TemporaryFailure,true).unwrap();
    assert_eq!(b.attempts,1);assert_eq!(b.due_at,b.last_observed_at.unwrap()+3600);
    let p=q.pause("S",&b.cursor).unwrap();let r=q.resume("S",&p.cursor,true).unwrap();
    let a=q.claim("S",&r.cursor).unwrap();let b=q.finish("S",&a.cursor,Outcome::AccessBlocked,true).unwrap();
    assert_eq!(b.status,Status::Paused);assert!(q.due().unwrap().is_empty());
    assert!(matches!(q.resume("S",&b.cursor,false),Err(ScheduleError::InvalidInput)));
}
#[test]
fn case_revision_change_rejects_claim_result(){
    let mut s=setup();let c=cursor(&s);
    let a={let mut q=s.scheduler();let t=q.create("S","C","I",&c,30,0,true).unwrap();q.claim("S",&t.cursor).unwrap()};
    s.apply("C",c.revision,Command::MarkUnverified{issue:"I".into(),state:State::Open,note:"fixture".into()}).unwrap();
    let mut q=s.scheduler();
    assert!(matches!(q.finish("S",&a.cursor,Outcome::MaterialFound,true),Err(ScheduleError::CaseChanged)));
    assert_eq!(q.get("S").unwrap().cursor,a.cursor);
}
#[test]
fn pause_invalidates_claim_and_recreated_plan_rejects_old_cursor(){
    let mut s=setup();let c=cursor(&s);let mut q=s.scheduler();
    let t=q.create("S","C","I",&c,30,0,true).unwrap();let a=q.claim("S",&t.cursor).unwrap();
    let p=q.pause("S",&a.cursor).unwrap();
    assert!(matches!(q.finish("S",&a.cursor,Outcome::MaterialFound,true),Err(ScheduleError::Stale)));
    q.delete("S",&p.cursor).unwrap();let n=q.create("S","C","I",&c,30,0,true).unwrap();
    assert_ne!(n.cursor.generation,t.cursor.generation);assert!(matches!(q.claim("S",&t.cursor),Err(ScheduleError::Stale)));
}
#[test]
fn case_deletion_cascades_and_not_applicable_cannot_claim(){
    let mut s=setup();let c=cursor(&s);
    let t=s.scheduler().create("S","C","I",&c,30,0,true).unwrap();
    let v=s.apply("C",c.revision,Command::NotApplicable{issue:"I".into(),rationale:"fixture".into()}).unwrap();
    assert!(matches!(s.scheduler().claim("S",&t.cursor),Err(ScheduleError::InvalidTransition)));
    s.delete_case("C",v.revision).unwrap();
    assert!(matches!(s.scheduler().get("S"),Err(ScheduleError::Missing)));
}
#[test]
fn persists_across_reopen_and_recovers_expired_lease(){
    let p=std::env::temp_dir().join(format!("opencase-schedule-{}-{}.sqlite",std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    let a={let mut s=Store::open(&p).unwrap();s.create("C","fixture").unwrap();
        s.apply("C",1,Command::AddIssue(Issue::new("I","fixture","criterion",Axis::Fact,1,1).unwrap())).unwrap();
        let c=cursor(&s);let mut q=s.scheduler();let t=q.create("S","C","I",&c,30,0,true).unwrap();
        let a=q.claim("S",&t.cursor).unwrap();assert!(matches!(q.recover("S",&a.cursor),Err(ScheduleError::InvalidTransition)));a};
    {let db=rusqlite::Connection::open(&p).unwrap();
        db.execute("UPDATE review_schedule SET payload=json_set(payload,'$.due_at',0,'$.lease_until',1) WHERE id='S'",[]).unwrap();}
    {let mut s=Store::open(&p).unwrap();let mut q=s.scheduler();
        assert_eq!(q.get("S").unwrap().cursor,a.cursor);
        assert!(matches!(q.finish("S",&a.cursor,Outcome::NoPublicResult,true),Err(ScheduleError::LeaseExpired)));
        let r=q.recover("S",&a.cursor).unwrap();
        assert_eq!(r.last_outcome,Some(Outcome::LeaseAbandoned));assert_eq!(r.status,Status::Ready);
        assert!(matches!(q.finish("S",&a.cursor,Outcome::MaterialFound,true),Err(ScheduleError::Stale)));}
    std::fs::remove_file(p).unwrap();
}
