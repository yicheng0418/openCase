use opencase_core::{adapter::{Fixture,OfflineSource,Session,SourceMode,Availability,RetrievalStatus},history::{Plan,Marker,Role,DAY,journal::JournalError},content::{self,IssueKind,Format},legal_guard::Access,storage::Store,identity::{Workspace,Hint},context::{self,Request,Response},State};
use std::time::Duration;
fn plan()->Plan{Plan::new(0,2*DAY-1,DAY,&["a"],&["repair"],8,DAY).unwrap()}
fn session(ready:Availability,reference:&str)->Session{
    let mut s=Session::new(8).unwrap();
    s.register(OfflineSource::new("a",SourceMode::NoticeIndex,Access::Confirmed,ready,Duration::ZERO,
        vec![Fixture::new("x",reference,"g",1,&["repair"]).unwrap()]).unwrap()).unwrap();s
}
fn marker(r:&str)->Marker{Marker::new(r,"event","scope",IssueKind::Rectification,Role::Promise,1,None).unwrap()}
#[test]
fn pending_and_failed_cells_remain_distinct(){
    let mut s=Store::open(":memory:").unwrap();let mut j=s.history_journal();let v=j.create("B",plan()).unwrap();
    assert_eq!(v.attempted_cells,0);assert!(matches!(j.report("B",&v.cursor),Err(JournalError::NotReady)));
    let mut unavailable=session(Availability::Unavailable,"synthetic:x");
    let v=j.step("B",&v.cursor,0,&mut unavailable,&[]).unwrap();
    assert_eq!(v.attempted_cells,1);assert_eq!(v.tasks[0].status,Some(RetrievalStatus::Unavailable));assert!(v.tasks[0].retryable);
    assert_eq!(v.tasks[1].status,None);
}
#[test]
fn retry_replaces_failed_cell_and_preserves_complete_cell(){
    let mut s=Store::open(":memory:").unwrap();let mut j=s.history_journal();let v=j.create("B",plan()).unwrap();
    let mut unavailable=session(Availability::Unavailable,"synthetic:x");
    let v=j.step("B",&v.cursor,0,&mut unavailable,&[]).unwrap();
    let mut ready=session(Availability::Ready,"synthetic:x");
    let v=j.step("B",&v.cursor,1,&mut ready,&[]).unwrap();
    let v=j.step("B",&v.cursor,0,&mut ready,&[marker("synthetic:x")]).unwrap();
    assert_eq!(v.complete_cells,2);
    assert!(matches!(j.step("B",&v.cursor,1,&mut ready,&[]),Err(JournalError::RetryForbidden)));
    let report=serde_json::to_value(j.report("B",&v.cursor).unwrap()).unwrap();
    assert_eq!(report["complete_cells"],2);assert_eq!(report["markers"].as_array().unwrap().len(),1);
}
#[test]
fn stale_cursor_and_recreated_batch_rejected(){
    let mut s=Store::open(":memory:").unwrap();let mut j=s.history_journal();let v=j.create("B",plan()).unwrap();
    let old=v.cursor.clone();let mut ready=session(Availability::Ready,"synthetic:x");
    let v=j.step("B",&v.cursor,0,&mut ready,&[]).unwrap();
    assert!(matches!(j.step("B",&old,1,&mut ready,&[]),Err(JournalError::Stale)));
    j.delete("B",&v.cursor).unwrap();let new=j.create("B",plan()).unwrap();
    assert_ne!(old.generation,new.cursor.generation);
    assert!(matches!(j.step("B",&old,1,&mut ready,&[]),Err(JournalError::Stale)));
}
#[test]
fn denied_source_never_retried(){
    let mut s=Store::open(":memory:").unwrap();let mut j=s.history_journal();let v=j.create("B",plan()).unwrap();
    let mut denied=session(Availability::Denied,"synthetic:x");
    let v=j.step("B",&v.cursor,0,&mut denied,&[]).unwrap();
    assert!(!v.tasks[0].retryable);
    assert!(matches!(j.step("B",&v.cursor,0,&mut denied,&[]),Err(JournalError::RetryForbidden)));
}
#[test]
fn batch_resumes_after_database_reopen(){
    let p=std::env::temp_dir().join(format!("opencase-history-{}-{}.sqlite",std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    let cursor={let mut s=Store::open(&p).unwrap();let mut j=s.history_journal();let v=j.create("B",plan()).unwrap();
        j.step("B",&v.cursor,0,&mut session(Availability::Ready,"synthetic:x"),&[marker("synthetic:x")]).unwrap().cursor};
    {let mut s=Store::open(&p).unwrap();let mut j=s.history_journal();let v=j.get("B").unwrap();assert_eq!(v.cursor,cursor);
        let v=j.step("B",&v.cursor,1,&mut session(Availability::Ready,"synthetic:x"),&[]).unwrap();assert_eq!(v.complete_cells,2);}
    std::fs::remove_file(p).unwrap();
}
#[test]
fn reviewed_candidate_reaches_existing_workflow_without_verifying(){
    let input=serde_json::json!({"version":1,"notices":[{"id":"N1","title":"fixture","statement":"将完成整改。"}]});
    let b=content::parse("fixture",Format::NoticeJson,input.to_string().as_bytes()).unwrap();
    let c=content::discover(&b).remove(0);let r=c.reference().to_owned();
    let mut s=Store::open(":memory:").unwrap();s.create("C","fixture").unwrap();
    let reviewed={let mut j=s.history_journal();let v=j.create("B",plan()).unwrap();
        let v=j.step("B",&v.cursor,0,&mut session(Availability::Ready,&r),&[marker(&r)]).unwrap();
        assert!(matches!(j.review_candidate("B",&v.cursor,&c,"event","wrong",true),Err(JournalError::UnmatchedCandidate)));
        assert!(matches!(j.review_candidate("B",&v.cursor,&c,"event","scope",false),Err(JournalError::ConfirmationRequired)));
        j.review_candidate("B",&v.cursor,&c,"event","scope",true).unwrap()};
    let mut w=Workspace::new();w.stage(reviewed.candidate.anchor().clone(),Hint::new("area","repair",None,Some(&reviewed.event_key)).unwrap()).unwrap();
    let cursor=match context::query(&s,"C",Request::Digest).unwrap(){Response::Digest{digest}=>digest.cursor,_=>panic!()};
    w.promote(&mut s,"C",&cursor,&reviewed.candidate,"I",&reviewed.scope_key,true).unwrap();
    assert_eq!(s.get("C").unwrap().case.issues().next().unwrap().state(),State::Unknown);
}
#[test]
fn conflicting_catalog_rolls_back_step(){
    let mut s=Store::open(":memory:").unwrap();let mut j=s.history_journal();let v=j.create("B",plan()).unwrap();
    let bad=Marker::new("synthetic:x","event","scope",IssueKind::Rectification,Role::Promise,2,None).unwrap();
    assert!(j.step("B",&v.cursor,0,&mut session(Availability::Ready,"synthetic:x"),&[bad]).is_err());
    let after=j.get("B").unwrap();assert_eq!(after.cursor,v.cursor);assert_eq!(after.attempted_cells,0);
}

#[test]
fn invalid_serialized_plan_never_constructs(){
    let mut raw=serde_json::to_value(plan()).unwrap();raw["width"]=0.into();
    assert!(serde_json::from_value::<Plan>(raw).is_err());
}
#[test]
fn expiry_blocks_reads_and_allows_purge(){
    let p=std::env::temp_dir().join(format!("opencase-history-expiry-{}-{}.sqlite",std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    {let mut s=Store::open(&p).unwrap();s.history_journal().create("B",plan()).unwrap();}
    {let raw=rusqlite::Connection::open(&p).unwrap();raw.execute("UPDATE history_batch SET created_at=0,expires_at=604800 WHERE id='B'",[]).unwrap();}
    {let mut s=Store::open(&p).unwrap();let mut j=s.history_journal();
        assert!(matches!(j.get("B"),Err(JournalError::Expired)));assert_eq!(j.purge_expired().unwrap(),1);
        assert!(matches!(j.get("B"),Err(JournalError::Missing)));}
    std::fs::remove_file(p).unwrap();
}
