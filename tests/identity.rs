use opencase_core::{content::{self,Format,Candidate,Anchor},context::{self,Cursor,Request,Response},identity::*,storage::Store,Axis,State};
fn fixture(id:&str,title:&str,statement:&str)->(Anchor,Candidate){
    let json=serde_json::json!({"version":1,"notices":[{"id":"N1","title":title,"statement":statement}]});
    let b=content::parse(id,Format::NoticeJson,json.to_string().as_bytes()).unwrap();
    (b.anchors().remove(0),content::discover(&b).remove(0))
}
fn hint(key:Option<&str>,day:Option<u32>)->Hint{Hint::new("area-a","repair",day,key).unwrap()}
fn cursor(s:&Store)->Cursor{
    match context::query(s,"C",Request::Digest).unwrap(){Response::Digest{digest}=>digest.cursor,_=>panic!()}
}
#[test]
fn fingerprint_separates_source_and_material_identity(){
    let (a,_)=fixture("a","title","将完成整改。");
    let (b,_)=fixture("b","title","将完成整改。");
    let (c,_)=fixture("a","changed","将完成整改。");
    assert_ne!(a.reference(),b.reference());assert_eq!(a.digest(),b.digest());
    assert_eq!(a.reference(),c.reference());assert_ne!(a.digest(),c.digest());
}
#[test]
fn staging_is_idempotent_and_changed_reference_is_blocked(){
    let (a,_)=fixture("a","title","将完成整改。");
    let (b,_)=fixture("a","changed","将完成整改。");
    let mut w=Workspace::new();
    assert_eq!(w.stage(a.clone(),hint(None,None)).unwrap(),StageResult::Added);
    assert_eq!(w.stage(a,hint(None,None)).unwrap(),StageResult::AlreadyPresent);
    assert!(matches!(w.stage(b,hint(None,None)),Err(IdentityError::ReferenceConflict)));
}
#[test]
fn different_titles_can_share_declared_event_key_but_not_auto_merge(){
    let (a,_)=fixture("a","initial report","将完成整改。");
    let (b,_)=fixture("b","later notice","将组织验收。");
    let mut w=Workspace::new();
    w.stage(a.clone(),hint(Some("incident-a"),Some(20000))).unwrap();
    w.stage(b.clone(),hint(Some("incident-a"),Some(20000))).unwrap();
    assert_eq!(w.compare(a.reference(),b.reference()).unwrap(),Relation::SharedDeclaredKey);
}
#[test]
fn conflicting_keys_override_identical_text(){
    let (a,_)=fixture("a","same","将完成整改。");
    let (b,_)=fixture("b","same","将完成整改。");
    let mut w=Workspace::new();
    w.stage(a.clone(),hint(Some("incident-a"),Some(20000))).unwrap();
    w.stage(b.clone(),hint(Some("incident-b"),Some(20000))).unwrap();
    assert_eq!(w.compare(a.reference(),b.reference()).unwrap(),Relation::ConflictingDeclaredKey);
}
#[test]
fn metadata_is_only_a_suggestion_and_unknown_dates_are_not_matches(){
    let (a,_)=fixture("a","first","将完成整改。");
    let (b,_)=fixture("b","second","将组织验收。");
    let (c,_)=fixture("c","third","将启动召回。");
    let mut w=Workspace::new();
    w.stage(a.clone(),hint(None,Some(20000))).unwrap();
    w.stage(b.clone(),hint(None,Some(20000))).unwrap();
    w.stage(c.clone(),hint(None,None)).unwrap();
    assert_eq!(w.compare(a.reference(),b.reference()).unwrap(),Relation::SimilarIncidentMetadata);
    assert_eq!(w.compare(a.reference(),c.reference()).unwrap(),Relation::Insufficient);
}
#[test]
fn human_confirmation_and_staged_anchor_are_required(){
    let (a,c)=fixture("a","title","将完成整改。");let mut w=Workspace::new();
    let mut s=Store::open(":memory:").unwrap();s.create("C","fixture").unwrap();let cur=cursor(&s);
    assert!(matches!(w.promote(&mut s,"C",&cur,&c,"I","scope",true),Err(IdentityError::UnknownAnchor)));
    w.stage(a,hint(None,None)).unwrap();
    assert!(matches!(w.promote(&mut s,"C",&cur,&c,"I","scope",false),Err(IdentityError::ConfirmationRequired)));
    assert_eq!(s.get("C").unwrap().revision,1);
}
#[test]
fn repeated_obligation_reuses_issue_and_adds_provenance(){
    let (a,c)=fixture("a","first","将完成整改。");
    let (b,d)=fixture("b","second","将限期整改。");
    let mut w=Workspace::new();w.stage(a,hint(None,None)).unwrap();w.stage(b,hint(None,None)).unwrap();
    let mut s=Store::open(":memory:").unwrap();s.create("C","fixture").unwrap();let cur=cursor(&s);
    let p=w.promote(&mut s,"C",&cur,&c,"I","scope",true).unwrap();assert!(p.created);
    let cur=cursor(&s);let p=w.promote(&mut s,"C",&cur,&d,"I2","scope",true).unwrap();
    assert!(!p.created&&p.anchor_added);assert_eq!(p.issue_id,"I");
    let cur=cursor(&s);assert_eq!(s.candidate_origins("C",&cur,"I").unwrap().len(),2);
    let p=w.promote(&mut s,"C",&cur,&d,"I2","scope",true).unwrap();
    assert!(!p.anchor_added);assert_eq!(p.revision,cur.revision);
    let v=s.get("C").unwrap();assert_eq!(v.case.issues().count(),1);
    assert_eq!(v.case.issues().next().unwrap().state(),State::Unknown);
    assert_eq!(v.case.progress(Axis::Disposition).percent(),Some(0.0));
}
#[test]
fn distinct_reviewed_scopes_do_not_merge(){
    let (a,c)=fixture("a","first","将完成整改。");let mut w=Workspace::new();w.stage(a,hint(None,None)).unwrap();
    let mut s=Store::open(":memory:").unwrap();s.create("C","fixture").unwrap();
    let cur=cursor(&s);w.promote(&mut s,"C",&cur,&c,"I","scope-a",true).unwrap();
    let cur=cursor(&s);w.promote(&mut s,"C",&cur,&c,"J","scope-b",true).unwrap();
    assert_eq!(s.get("C").unwrap().case.issues().count(),2);
}
#[test]
fn stale_and_recreated_case_cursors_cannot_promote(){
    let (a,c)=fixture("a","first","将完成整改。");let mut w=Workspace::new();w.stage(a,hint(None,None)).unwrap();
    let mut s=Store::open(":memory:").unwrap();s.create("C","fixture").unwrap();let old=cursor(&s);
    s.delete_case("C",1).unwrap();s.create("C","fixture").unwrap();
    assert!(matches!(w.promote(&mut s,"C",&old,&c,"I","scope",true),Err(IdentityError::StaleCursor)));
    let cur=cursor(&s);w.promote(&mut s,"C",&cur,&c,"I","scope",true).unwrap();
    assert!(matches!(w.promote(&mut s,"C",&cur,&c,"J","scope-b",true),Err(IdentityError::StaleCursor)));
}
#[test]
fn durable_anchor_conflict_rolls_back_promotion(){
    let (a,c)=fixture("a","first","将完成整改。");let (b,d)=fixture("a","changed","将组织验收。");
    let mut w=Workspace::new();w.stage(a,hint(None,None)).unwrap();
    let mut s=Store::open(":memory:").unwrap();s.create("C","fixture").unwrap();
    let cur=cursor(&s);w.promote(&mut s,"C",&cur,&c,"I","scope",true).unwrap();
    let cur=cursor(&s);let mut w2=Workspace::new();w2.stage(b,hint(None,None)).unwrap();
    assert!(matches!(w2.promote(&mut s,"C",&cur,&d,"J","scope-b",true),Err(IdentityError::ReferenceConflict)));
    assert_eq!(s.get("C").unwrap().revision,cur.revision);
    assert_eq!(s.get("C").unwrap().case.issues().count(),1);
}
#[test]
fn case_deletion_removes_durable_provenance(){
    let (a,c)=fixture("a","first","将完成整改。");let mut w=Workspace::new();w.stage(a,hint(None,None)).unwrap();
    let mut s=Store::open(":memory:").unwrap();s.create("C","fixture").unwrap();
    let cur=cursor(&s);let p=w.promote(&mut s,"C",&cur,&c,"I","scope",true).unwrap();
    s.delete_case("C",p.revision).unwrap();s.create("C","fixture").unwrap();
    let cur=cursor(&s);let p=w.promote(&mut s,"C",&cur,&c,"J","scope",true).unwrap();
    assert!(p.created);assert_eq!(p.issue_id,"J");
}
