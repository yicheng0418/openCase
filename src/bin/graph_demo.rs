use opencase_core::{*,storage::{Store,Command},legal_guard::*,context::{self,Request,Response}};
fn main(){
    let mut s=Store::open(":memory:").unwrap();s.create("C","Synthetic graph").unwrap();
    let mut rev=s.apply("C",1,Command::AddIssue(Issue::new("I","Synthetic question","criterion",Axis::Fact,1,2).unwrap())).unwrap().revision;
    let request=AdmissionRequest{source:SourceKind::Synthetic,access:Access::Confirmed,purpose:Purpose::FixtureTesting,
        data_class:DataClass::NonPersonal,necessity:Finding::Confirmed,retention_days:7};
    for (id,reference,origin,direction,accept) in [
        ("A","synthetic:notice","g1",Direction::Supports,true),
        ("B","synthetic:notice","g2",Direction::Supports,true),
        ("C","synthetic:repost","g2",Direction::Supports,true),
        ("D","synthetic:inspection","g3",Direction::Supports,true),
        ("R","synthetic:counter","g4",Direction::Refutes,false)]{
        rev=s.apply("C",rev,Command::AddEvidence{evidence:Evidence::new(id,reference,origin,direction).unwrap(),request:request.clone()}).unwrap().revision;
        rev=s.apply("C",rev,Command::Link{issue:"I".into(),evidence:id.into()}).unwrap().revision;
        if accept{rev=s.apply("C",rev,Command::Accept{evidence:id.into(),note:"fixture".into()}).unwrap().revision;}
    }
    let cursor=match context::query(&s,"C",Request::Digest).unwrap(){Response::Digest{digest}=>digest.cursor,_=>panic!()};
    println!("{}",serde_json::to_string(&s.evidence_graph("C","I",&cursor).unwrap()).unwrap());
}
