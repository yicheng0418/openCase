use opencase_core::{adapter::{Fixture,OfflineSource,Session,SourceMode,Availability},history::{self,Plan,Marker,Role,HistoryError,DAY},content::IssueKind,legal_guard::Access};
use serde_json::Value;
use std::time::Duration;
fn plan(sources:&[&str],limit:usize)->Plan{Plan::new(0,3*DAY-1,DAY,sources,&["repair"],limit,DAY).unwrap()}
fn source(id:&str,a:Access,b:Availability,records:Vec<Fixture>)->OfflineSource{
    OfflineSource::new(id,SourceMode::NoticeIndex,a,b,Duration::ZERO,records).unwrap()
}
fn hit(id:&str,t:u64)->Fixture{Fixture::new(id,&format!("synthetic:{id}"),"g",t,&["repair"]).unwrap()}
fn marker(id:&str,t:u64)->Marker{Marker::new(&format!("synthetic:{id}"),"event","scope",IssueKind::Rectification,Role::Promise,t,None).unwrap()}
fn json(s:&mut Session,p:&Plan,c:&[Marker])->Value{serde_json::to_value(history::scan(s,p,c).unwrap()).unwrap()}
#[test]
fn windows_are_disjoint_inclusive_and_cover_end(){
    let p=Plan::new(7,2*DAY+10,DAY,&["a"],&["repair"],1,DAY).unwrap();
    let w=p.windows();assert_eq!(w.len(),3);assert_eq!(w[0].from,7);
    assert_eq!(w[0].through+1,w[1].from);assert_eq!(w[1].through+1,w[2].from);assert_eq!(w[2].through,2*DAY+10);
}
#[test]
fn overflow_and_unbounded_plans_fail(){
    assert!(Plan::new(0,u64::MAX,DAY,&["a"],&["repair"],1,DAY).is_err());
    assert!(Plan::new(0,100*DAY,DAY,&["a"],&["repair"],1,DAY).is_err());
    assert!(Plan::new(0,DAY,DAY,&["a","a"],&["repair"],1,DAY).is_err());
    assert!(Plan::new(0,DAY,DAY,&["a"],&[],1,DAY).is_err());
}
#[test]
fn boundary_records_once_and_catalog_not_retrieved_is_not_returned(){
    let mut s=Session::new(3).unwrap();s.register(source("a",Access::Confirmed,Availability::Ready,vec![hit("x",DAY-1),hit("y",DAY)])).unwrap();
    let j=json(&mut s,&plan(&["a"],8),&[marker("x",DAY-1),marker("y",DAY),marker("z",DAY)]);
    assert_eq!(j["markers"].as_array().unwrap().len(),2);
    assert_eq!(j["windows"][0]["cells"][0]["returned"],1);assert_eq!(j["windows"][1]["cells"][0]["returned"],1);
    assert_eq!(j["complete_cells"],3);
}
#[test]
fn denied_truncated_and_budget_exhausted_are_not_complete(){
    let mut s=Session::new(1).unwrap();
    s.register(source("a",Access::Confirmed,Availability::Ready,vec![hit("x",1),hit("y",2)])).unwrap();
    s.register(source("b",Access::Denied,Availability::Ready,vec![])).unwrap();
    let j=json(&mut s,&plan(&["a","b"],1),&[]);
    assert_eq!(j["total_cells"],6);assert_eq!(j["complete_cells"],0);
    assert_eq!(j["windows"][0]["cells"][0]["status"],"Truncated");
    assert_eq!(j["windows"][0]["cells"][1]["status"],"AccessDenied");
    assert_eq!(j["windows"][1]["cells"][0]["status"],"BudgetExhausted");
    assert_eq!(j["unclassified_hits"],1);
}
#[test]
fn cross_source_repeated_ref_deduplicates_marker(){
    let mut s=Session::new(6).unwrap();
    for id in ["a","b"]{s.register(source(id,Access::Confirmed,Availability::Ready,vec![hit("x",1)])).unwrap();}
    let j=json(&mut s,&plan(&["a","b"],8),&[marker("x",1)]);
    assert_eq!(j["markers"].as_array().unwrap().len(),1);assert_eq!(j["unclassified_hits"],0);
}
#[test]
fn catalog_timestamp_mismatch_is_rejected(){
    let mut s=Session::new(3).unwrap();s.register(source("a",Access::Confirmed,Availability::Ready,vec![hit("x",1)])).unwrap();
    assert!(matches!(history::scan(&mut s,&plan(&["a"],8),&[marker("x",2)]),Err(HistoryError::ReferenceConflict)));
}
#[test]
fn duplicate_catalog_rejected_and_incident_not_publication(){
    let mut s=Session::new(3).unwrap();s.register(source("a",Access::Confirmed,Availability::Ready,vec![])).unwrap();
    assert!(matches!(history::scan(&mut s,&plan(&["a"],8),&[marker("x",1),marker("x",1)]),Err(HistoryError::DuplicateMarker)));
    assert!(Marker::new("synthetic:x","event","scope",IssueKind::Rectification,Role::Promise,1,Some(2)).is_err());
}
#[test]
fn cooldown_creates_blind_windows_not_empty_success(){
    let mut s=Session::new(3).unwrap();s.register(OfflineSource::new("a",SourceMode::Feed,Access::Confirmed,Availability::Ready,Duration::from_secs(3600),vec![]).unwrap()).unwrap();
    let j=json(&mut s,&plan(&["a"],8),&[]);
    assert_eq!(j["complete_cells"],1);assert_eq!(j["windows"][1]["cells"][0]["status"],"Cooldown");
}
