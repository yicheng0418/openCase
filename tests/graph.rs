use opencase_core::{*,context::{self,Request,Response,Cursor},storage::{Store,Command},legal_guard::*,graph::GraphError};
fn cur(s:&Store)->Cursor{
    match context::query(s,"C",Request::Digest).unwrap(){Response::Digest{digest}=>digest.cursor,_=>panic!()}
}
fn setup()->Store{
    let mut s=Store::open(":memory:").unwrap();s.create("C","Synthetic").unwrap();
    s.apply("C",1,Command::AddIssue(Issue::new("I","fixture","criterion",Axis::Fact,1,1).unwrap())).unwrap();
    let req=AdmissionRequest{source:SourceKind::Synthetic,access:Access::Confirmed,purpose:Purpose::FixtureTesting,
        data_class:DataClass::NonPersonal,necessity:Finding::Confirmed,retention_days:7};
    s.apply("C",2,Command::AddEvidence{evidence:Evidence::new("E","synthetic:one","g",Direction::Supports).unwrap(),request:req}).unwrap();
    s.apply("C",3,Command::Link{issue:"I".into(),evidence:"E".into()}).unwrap();s
}
#[test]
fn current_graph_excludes_body_and_withdrawn(){
    let mut s=setup();let c=cur(&s);
    let p=serde_json::to_value(s.evidence_graph("C","I",&c).unwrap()).unwrap();
    assert_eq!(p["edges"][0]["status"],"Pending");assert!(p["edges"][0].get("body").is_none());
    s.apply("C",4,Command::Withdraw{evidence:"E".into(),reason:"fixture secret".into()}).unwrap();
    let p=serde_json::to_value(s.evidence_graph("C","I",&cur(&s)).unwrap()).unwrap();
    assert_eq!(p["edges"].as_array().unwrap().len(),0);
    assert!(!p.to_string().contains("fixture secret"));
}
#[test]
fn graph_requires_current_cursor(){
    let mut s=setup();let old=cur(&s);
    s.apply("C",4,Command::Accept{evidence:"E".into(),note:"fixture".into()}).unwrap();
    assert!(matches!(s.evidence_graph("C","I",&old),Err(GraphError::StaleCursor)));
    assert!(matches!(s.evidence_graph("C","missing",&cur(&s)),Err(GraphError::UnknownIssue)));
}
