use opencase_core::{context::*, storage::{Store,Command,StoreError}, legal_guard::*, Axis,Issue,Evidence,Direction,Review,SearchOutcome};
fn fixture(s: &mut Store) {
    s.create("C","Synthetic case").unwrap();
    s.apply("C",1,Command::AddIssue(Issue::new("I","Q","criterion",Axis::Fact,1,1).unwrap())).unwrap();
}
fn cursor(s: &Store) -> Cursor {
    match query(s,"C",Request::Digest).unwrap() { Response::Digest { digest } => digest.cursor, _=>panic!() }
}
fn add(s: &mut Store, rev:i64, id:&str) {
    s.apply("C",rev,Command::AddIssue(Issue::new(id,"Q","criterion",Axis::Disposition,1,1).unwrap())).unwrap();
}
fn admission() -> AdmissionRequest {
    AdmissionRequest { source:SourceKind::Synthetic, access:Access::Confirmed, purpose:Purpose::FixtureTesting,
        data_class:DataClass::NonPersonal, necessity:Finding::Confirmed, retention_days:7 }
}
#[test]
fn unchanged_is_a_small_response() {
    let mut s=Store::open(":memory:").unwrap(); fixture(&mut s);
    let r=query(&s,"C",Request::Changes { since:cursor(&s),limit:10 }).unwrap();
    assert!(matches!(&r,Response::Unchanged{..}));
    assert!(serde_json::to_vec(&r).unwrap().len()<160);
}
#[test]
fn incremental_metadata_is_paginated() {
    let mut s=Store::open(":memory:").unwrap(); fixture(&mut s); let cur=cursor(&s);
    add(&mut s,2,"J"); add(&mut s,3,"K");
    let r=query(&s,"C",Request::Changes { since:cur.clone(),limit:1 }).unwrap();
    match r { Response::Changes{digest,changes,next_revision}=>{
        assert_eq!(digest.cursor.revision,4); assert_eq!(changes[0].revision,3); assert_eq!(next_revision,Some(3));
    },_=>panic!() }
    let r=query(&s,"C",Request::Changes{since:Cursor{revision:3,..cur},limit:1}).unwrap();
    assert!(matches!(r,Response::Changes{next_revision:None,..}));
}
#[test]
fn reused_case_id_resets_cursor() {
    let mut s=Store::open(":memory:").unwrap(); fixture(&mut s); let old=cursor(&s);
    s.delete_case("C",2).unwrap(); fixture(&mut s);
    assert!(matches!(query(&s,"C",Request::Changes{since:old.clone(),limit:1}).unwrap(),Response::ResetRequired{..}));
    assert!(matches!(query(&s,"C",Request::OpenIssues{cursor:old,offset:0,limit:1}),Err(ContextError::StaleCursor)));
}
#[test]
fn page_is_bound_to_revision() {
    let mut s=Store::open(":memory:").unwrap(); fixture(&mut s); let old=cursor(&s);
    add(&mut s,2,"J");
    assert!(matches!(query(&s,"C",Request::OpenIssues{cursor:old,offset:0,limit:1}),Err(ContextError::StaleCursor)));
    match query(&s,"C",Request::OpenIssues{cursor:cursor(&s),offset:0,limit:1}).unwrap() {
        Response::OpenIssues{items,next_offset,..}=>{assert_eq!(items[0].id,"I");assert_eq!(next_offset,Some(1));},_=>panic!()
    }
}
#[test]
fn text_is_utf8_bounded_and_explicit() {
    let mut s=Store::open(":memory:").unwrap(); s.create("C","fixture").unwrap();
    s.apply("C",1,Command::AddIssue(Issue::new("I",&"测".repeat(500),"criterion",Axis::Fact,1,1).unwrap())).unwrap();
    match query(&s,"C",Request::OpenIssues{cursor:cursor(&s),offset:0,limit:1}).unwrap(){
        Response::OpenIssues{items,..}=>{assert!(items[0].text_truncated);assert!(items[0].question.len()<=512);},_=>panic!()
    }
}
#[test]
fn withdrawn_evidence_and_notes_not_sent() {
    let mut s=Store::open(":memory:").unwrap(); fixture(&mut s);
    s.apply("C",2,Command::AddEvidence{evidence:Evidence::new("E","synthetic:fixture","origin",Direction::Supports).unwrap(),request:admission()}).unwrap();
    s.apply("C",3,Command::Link{issue:"I".into(),evidence:"E".into()}).unwrap();
    let p=query(&s,"C",Request::EvidenceRefs{cursor:cursor(&s),issue:"I".into(),offset:0,limit:1}).unwrap();
    assert!(matches!(p,Response::EvidenceRefs{items,..} if items.len()==1 && items[0].status==opencase_core::EvidenceStatus::Pending));
    s.apply("C",4,Command::Withdraw{evidence:"E".into(),reason:"private-note-fixture".into()}).unwrap();
    let p=query(&s,"C",Request::EvidenceRefs{cursor:cursor(&s),issue:"I".into(),offset:0,limit:1}).unwrap();
    assert!(matches!(&p,Response::EvidenceRefs{items,..} if items.is_empty()));
    assert!(!serde_json::to_string(&p).unwrap().contains("private-note-fixture"));
}
#[test]
fn invalid_pages_and_missing_cases_fail() {
    let mut s=Store::open(":memory:").unwrap(); fixture(&mut s);
    assert!(matches!(query(&s,"C",Request::OpenIssues{cursor:cursor(&s),offset:0,limit:MAX_PAGE+1}),Err(ContextError::InvalidPage)));
    assert!(matches!(query(&s,"missing",Request::Digest),Err(ContextError::Store(StoreError::MissingCase))));
}
#[test]
fn search_notes_do_not_leak_into_changes() {
    let mut s=Store::open(":memory:").unwrap(); fixture(&mut s);let cur=cursor(&s);
    s.apply("C",2,Command::Review(Review{issue_id:"I".into(),date:"2026-12-17".into(),scope:"private-note-fixture".into(),outcome:SearchOutcome::NoPublicResult})).unwrap();
    let p=query(&s,"C",Request::Changes{since:cur,limit:10}).unwrap();
    assert!(!serde_json::to_string(&p).unwrap().contains("private-note-fixture"));
}
#[test]
fn v1_schema_migrates_and_cursor_survives_reopen() {
    let path=std::env::temp_dir().join(format!("opencase-context-{}-{}.sqlite",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    {let raw=rusqlite::Connection::open(&path).unwrap();
    raw.execute_batch(include_str!("../migrations/001_initial.sql")).unwrap();}
    let before={let mut s=Store::open(&path).unwrap();fixture(&mut s);cursor(&s)};
    {let s=Store::open(&path).unwrap();assert_eq!(cursor(&s),before);}
    std::fs::remove_file(path).unwrap();
}
