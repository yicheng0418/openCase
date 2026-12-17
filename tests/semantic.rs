use opencase_core::{content::{self,Format},semantic::*,identity::{Workspace,Hint},context::{self,Request,Response},storage::Store,Axis,State};
use serde_json::{json,Value};

fn batch()->content::Batch{
    let j=json!({"version":1,"notices":[
        {"id":"N1","title":"合成报告","statement":"待调查结束，结果将向公众说明。"},
        {"id":"N2","title":"合成进展","statement":"如果资金到位，才启动整改。"},
        {"id":"N3","title":"合成后续","statement":"整改已完成，等待验收。"}
    ]});
    content::parse("fixture",Format::NoticeJson,j.to_string().as_bytes()).unwrap()
}
fn consent()->Consent{Consent{synthetic_only:true,local_processing:true,approved:true}}
fn span(d:&InputDocument)->Value{
    json!({"reference":d.reference(),"digest":d.digest(),"start":0,"end":d.statement().len(),"quote":d.statement()})
}
fn issue(d:&InputDocument,kind:&str,posture:&str)->Value{json!({"kind":kind,"posture":posture,"span":span(d)})}
fn wire(issues:Vec<Value>,relations:Vec<Value>)->Value{json!({"version":1,"issues":issues,"relations":relations})}
struct Mock<F>(F);
impl<F:Fn(&Input)->Value> SemanticProvider for Mock<F>{
    fn propose(&self,input:&Input)->Result<Vec<u8>,SemanticError>{Ok((self.0)(input).to_string().into_bytes())}
}
#[test]
fn paraphrase_can_enter_reviewed_candidate_flow(){
    let b=batch();
    assert!(content::discover(&b).is_empty());
    let m=Mock(|i:&Input|wire(vec![issue(&i.documents()[0],"InvestigationResult","ExplicitCommitment")],vec![]));
    let mut p=analyze(&m,&b,&[0],consent()).unwrap();
    assert_eq!(p.issues.len(),1);
    let a=p.issues[0].citation().anchor().clone();
    let candidate=p.issues.remove(0).into_candidate(true).unwrap();
    let mut w=Workspace::new();w.stage(a,Hint::new("area","repair",None,None).unwrap()).unwrap();
    let mut s=Store::open(":memory:").unwrap();s.create("C","fixture").unwrap();
    let cur=match context::query(&s,"C",Request::Digest).unwrap(){Response::Digest{digest}=>digest.cursor,_=>panic!()};
    w.promote(&mut s,"C",&cur,&candidate,"I","scope",true).unwrap();
    let v=s.get("C").unwrap();assert_eq!(v.case.issues().next().unwrap().state(),State::Unknown);
    assert_eq!(v.case.progress(Axis::Fact).percent(),Some(0.0));
}
#[test]
fn consent_and_selection_checked_before_provider(){
    let b=batch();let m=Mock(|_:&Input|->Value{panic!("provider must not run")});
    let mut c=consent();c.local_processing=false;
    assert!(matches!(analyze(&m,&b,&[0],c),Err(SemanticError::ConsentRequired)));
    for sel in [&[][..],&[0,0][..],&[99][..]]{
        assert!(matches!(analyze(&m,&b,sel,consent()),Err(SemanticError::InvalidSelection)));
    }
}
#[test]
fn only_selected_documents_transmitted(){
    let b=batch();let m=Mock(|i:&Input|{assert_eq!(i.documents().len(),1);assert!(i.documents()[0].reference().ends_with("N2"));wire(vec![],vec![])});
    assert!(analyze(&m,&b,&[1],consent()).unwrap().issues.is_empty());
}
#[test]
fn invented_quote_rejected(){
    let b=batch();let m=Mock(|i:&Input|{let mut x=issue(&i.documents()[0],"InvestigationResult","ExplicitCommitment");x["span"]["quote"]=json!("捏造的内容");wire(vec![x],vec![])});
    assert!(matches!(analyze(&m,&b,&[0],consent()),Err(SemanticError::QuoteMismatch)));
}
#[test]
fn unknown_reference_and_changed_digest_rejected(){
    let b=batch();
    let m=Mock(|i:&Input|{let mut x=issue(&i.documents()[0],"Rectification","Uncertain");x["span"]["reference"]=json!("synthetic:other");wire(vec![x],vec![])});
    assert!(matches!(analyze(&m,&b,&[0],consent()),Err(SemanticError::UnknownReference)));
    let m=Mock(|i:&Input|{let mut x=issue(&i.documents()[0],"Rectification","Uncertain");x["span"]["digest"]=json!("old");wire(vec![x],vec![])});
    assert!(matches!(analyze(&m,&b,&[0],consent()),Err(SemanticError::DigestMismatch)));
}
#[test]
fn invalid_utf8_offsets_rejected(){
    let b=batch();let m=Mock(|i:&Input|{let mut x=issue(&i.documents()[0],"Rectification","Uncertain");x["span"]["start"]=json!(1);wire(vec![x],vec![])});
    assert!(matches!(analyze(&m,&b,&[0],consent()),Err(SemanticError::InvalidSpan)));
}
#[test]
fn non_explicit_postures_never_promote_even_after_confirmation(){
    let b=batch();
    for posture in ["Conditional","Historical","CompletionClaim","Negated","Uncertain"]{
        let m=Mock(|i:&Input|wire(vec![issue(&i.documents()[0],"Rectification",posture)],vec![]));
        let mut p=analyze(&m,&b,&[1],consent()).unwrap();
        assert!(matches!(p.issues.remove(0).into_candidate(true),Err(SemanticError::NotPromotable)));
    }
}
#[test]
fn explicit_still_requires_confirmation(){
    let b=batch();let m=Mock(|i:&Input|wire(vec![issue(&i.documents()[0],"InvestigationResult","ExplicitCommitment")],vec![]));
    let mut p=analyze(&m,&b,&[0],consent()).unwrap();
    assert!(matches!(p.issues.remove(0).into_candidate(false),Err(SemanticError::ConfirmationRequired)));
}
#[test]
fn unknown_fields_and_status_instructions_are_rejected(){
    let b=batch();let m=Mock(|i:&Input|{let mut x=issue(&i.documents()[0],"Rectification","ExplicitCommitment");x["status"]=json!("Resolved");wire(vec![x],vec![])});
    assert!(matches!(analyze(&m,&b,&[0],consent()),Err(SemanticError::InvalidJson)));
    let m=Mock(|_:&Input|json!({"version":99,"issues":[],"relations":[]}));
    assert!(matches!(analyze(&m,&b,&[0],consent()),Err(SemanticError::VersionMismatch)));
}
#[test]
fn duplicate_citation_with_conflicting_labels_rejected(){
    let b=batch();let m=Mock(|i:&Input|wire(vec![issue(&i.documents()[0],"Rectification","ExplicitCommitment"),issue(&i.documents()[0],"Rectification","CompletionClaim")],vec![]));
    assert!(matches!(analyze(&m,&b,&[0],consent()),Err(SemanticError::DuplicateProposal)));
}
#[test]
fn relations_require_two_distinct_anchored_materials(){
    let b=batch();let m=Mock(|i:&Input|wire(vec![],vec![json!({"kind":"PossibleContradiction","left":span(&i.documents()[0]),"right":span(&i.documents()[1])})]));
    let p=analyze(&m,&b,&[0,2],consent()).unwrap();
    assert_eq!(p.relations.len(),1);assert!(p.issues.is_empty());
    assert!(!serde_json::to_string(&p).unwrap().contains("整改已完成"));
    let m=Mock(|i:&Input|wire(vec![],vec![json!({"kind":"PossibleSameEvent","left":span(&i.documents()[0]),"right":span(&i.documents()[0])})]));
    assert!(matches!(analyze(&m,&b,&[0],consent()),Err(SemanticError::InvalidPair)));
}
#[test]
fn output_budget_and_proposal_count_are_bounded(){
    struct Big;
    impl SemanticProvider for Big{fn propose(&self,_:&Input)->Result<Vec<u8>,SemanticError>{Ok(vec![b'x';MAX_REPLY_BYTES+1])}}
    let b=batch();
    assert!(matches!(analyze(&Big,&b,&[0],consent()),Err(SemanticError::ReplyTooLarge)));
    let m=Mock(|i:&Input|wire(vec![issue(&i.documents()[0],"Rectification","Uncertain");MAX_PROPOSALS+1],vec![]));
    assert!(matches!(analyze(&m,&b,&[0],consent()),Err(SemanticError::TooManyProposals)));
}
