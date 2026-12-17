use opencase_core::adapter::*;
use opencase_core::{legal_guard::*, storage::{Store, Command}, Axis, Direction, Issue, State};
use std::time::Duration;

fn item(id: &str, origin: &str, time: u64) -> Fixture {
    Fixture::new(id, &format!("synthetic:{id}"), origin, time, &["repair"]).unwrap()
}
fn source(id: &str, access: Access, availability: Availability, records: Vec<Fixture>) -> OfflineSource {
    OfflineSource::new(id, SourceMode::SearchIndex, access, availability, Duration::ZERO, records).unwrap()
}
fn scope(limit: usize) -> Scope { Scope::new(&["repair"], 10, 20, limit).unwrap() }
fn request() -> AdmissionRequest {
    AdmissionRequest { source: SourceKind::Synthetic, access: Access::Confirmed,
        purpose: Purpose::FixtureTesting, data_class: DataClass::NonPersonal,
        necessity: Finding::Confirmed, retention_days: 7 }
}

#[test]
fn time_window_and_truncation_are_reported() {
    let mut s = Session::new(2).unwrap();
    s.register(source("a", Access::Confirmed, Availability::Ready,
        vec![item("old","o",9),item("first","o",10),item("last","o",20),item("future","p",21)])).unwrap();
    let p = s.search(&["a"], &scope(1)).unwrap();
    assert_eq!(p.coverage[0].status, RetrievalStatus::Truncated);
    assert_eq!(p.coverage[0].matched, Some(2));
    assert_eq!(p.candidates[0].reference(),"synthetic:last");
    assert!(!p.empty_within_scope());
}
#[test]
fn empty_scope_is_not_network_failure() {
    let mut s = Session::new(3).unwrap();
    s.register(source("a",Access::Confirmed,Availability::Ready,vec![])).unwrap();
    s.register(source("b",Access::Confirmed,Availability::Unavailable,vec![])).unwrap();
    assert!(s.search(&["a"],&scope(1)).unwrap().empty_within_scope());
    let p = s.search(&["a","b"],&scope(1)).unwrap();
    assert!(!p.empty_within_scope());
    assert_eq!(p.coverage[1].status,RetrievalStatus::Unavailable);
    assert_eq!(p.coverage[1].matched,None);
}
#[test]
fn permissions_block_without_spending_budget() {
    let mut s=Session::new(1).unwrap();
    s.register(source("a",Access::Denied,Availability::Ready,vec![item("x","o",15)])).unwrap();
    s.register(source("b",Access::Unknown,Availability::Ready,vec![])).unwrap();
    let p=s.search(&["a","b"],&scope(1)).unwrap();
    assert_eq!(p.coverage[0].status,RetrievalStatus::AccessDenied);
    assert_eq!(p.coverage[1].status,RetrievalStatus::AccessUnknown);
    assert!(p.candidates.is_empty());
    assert_eq!(p.remaining_requests,1);
}
#[test]
fn rate_limit_and_budget_are_distinct() {
    let mut s=Session::new(1).unwrap();
    s.register(source("a",Access::Confirmed,Availability::RateLimited,vec![])).unwrap();
    s.register(source("b",Access::Confirmed,Availability::Ready,vec![])).unwrap();
    let p=s.search(&["a","b"],&scope(1)).unwrap();
    assert_eq!(p.coverage[0].status,RetrievalStatus::RateLimited);
    assert_eq!(p.coverage[1].status,RetrievalStatus::BudgetExhausted);
    assert!(!p.empty_within_scope());
}
#[test]
fn cooldown_prevents_repeat_attempt() {
    let mut s=Session::new(3).unwrap();
    s.register(OfflineSource::new("a",SourceMode::Feed,Access::Confirmed,
        Availability::Ready,Duration::from_secs(3600),vec![]).unwrap()).unwrap();
    s.search(&["a"],&scope(1)).unwrap();
    let p=s.search(&["a"],&scope(1)).unwrap();
    assert_eq!(p.coverage[0].status,RetrievalStatus::Cooldown);
    assert_eq!(p.remaining_requests,2);
}
#[test]
fn duplicates_and_unknown_sources_fail_before_retrieval() {
    let mut s=Session::new(2).unwrap();
    s.register(source("a",Access::Confirmed,Availability::Ready,vec![])).unwrap();
    assert!(matches!(s.register(source("a",Access::Confirmed,Availability::Ready,vec![])),Err(AdapterError::DuplicateSource)));
    assert!(matches!(s.search(&["a","missing"],&scope(1)),Err(AdapterError::UnknownSource)));
    assert!(matches!(s.search(&["a","a"],&scope(1)),Err(AdapterError::InvalidScope)));
    assert_eq!(s.search(&["a"],&scope(1)).unwrap().remaining_requests,1);
}
#[test]
fn common_origin_is_counted_once_without_claiming_independence() {
    let mut s=Session::new(2).unwrap();
    s.register(source("a",Access::Confirmed,Availability::Ready,vec![item("x","same",15)])).unwrap();
    s.register(source("b",Access::Confirmed,Availability::Ready,vec![item("y","same",15)])).unwrap();
    let p=s.search(&["a","b"],&scope(2)).unwrap();
    assert_eq!(p.candidates.len(),2);
    assert_eq!(p.declared_origin_groups,1);
    let json=serde_json::to_value(&p).unwrap();
    assert!(json["candidates"][0].get("body").is_none());
}
#[test]
fn only_pending_candidate_can_enter_store_and_policy_is_rechecked() {
    let mut session=Session::new(1).unwrap();
    session.register(source("a",Access::Confirmed,Availability::Ready,vec![item("x","o",15)])).unwrap();
    let p=session.search(&["a"],&scope(1)).unwrap();
    let mut r=request(); r.access=Access::Unknown;
    assert!(matches!(p.candidates[0].propose("E",Direction::Supports,r),Err(AdapterError::Policy(_))));
    let mut store=Store::open(":memory:").unwrap();
    store.create("C","Synthetic case").unwrap();
    store.apply("C",1,Command::AddIssue(Issue::new("I","Q","Criterion",Axis::Fact,1,1).unwrap())).unwrap();
    let cmd=p.candidates[0].propose("E",Direction::Supports,request()).unwrap();
    let v=store.apply("C",2,cmd).unwrap();
    assert_eq!(v.case.issues().next().unwrap().state(),State::Unknown);
    assert_eq!(v.case.progress(Axis::Fact).percent(),Some(0.0));
}
#[test]
fn unbounded_queries_and_non_fixture_refs_are_rejected() {
    assert!(Scope::new(&[],0,20,1).is_err());
    assert!(Scope::new(&["repair"],20,10,1).is_err());
    assert!(Scope::new(&["repair"],0,20,MAX_RESULTS+1).is_err());
    assert!(Fixture::new("x","https://example.invalid","o",15,&["repair"]).is_err());
    assert!(Session::new(0).is_err());
}
