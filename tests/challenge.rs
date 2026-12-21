use opencase_core::{*,challenge::{self,Decision,ChallengeError},storage::{Store,Command,StoreError},context::{self,Cursor,Request,Response},legal_guard::*};
fn cur(s:&Store)->Cursor{
    match context::query(s,"C",Request::Digest).unwrap(){Response::Digest{digest}=>digest.cursor,_=>panic!()}
}
fn review(outcome:SearchOutcome)->Review{
    Review{issue_id:"I".into(),date:"2026-12-21".into(),scope:"Synthetic follow-up and counterevidence".into(),outcome}
}
fn setup()->Store{
    let mut s=Store::open(":memory:").unwrap();s.create("C","fixture").unwrap();
    s.apply("C",1,Command::AddIssue(Issue::new("I","Q","criterion",Axis::Fact,1,1).unwrap())).unwrap();
    let request=AdmissionRequest{source:SourceKind::Synthetic,access:Access::Confirmed,purpose:Purpose::FixtureTesting,
        data_class:DataClass::NonPersonal,necessity:Finding::Confirmed,retention_days:7};
    s.apply("C",2,Command::AddEvidence{evidence:Evidence::new("E","synthetic:one","g",Direction::Supports).unwrap(),request}).unwrap();
    s.apply("C",3,Command::Link{issue:"I".into(),evidence:"E".into()}).unwrap();
    s.apply("C",4,Command::Accept{evidence:"E".into(),note:"fixture".into()}).unwrap();
    let checklist=RdvpChecklist{source_credibility:Finding::Confirmed,disputed_content_investigated:Finding::Confirmed,
        timeliness_checked:Finding::Confirmed,public_order_considered:Finding::Confirmed,reputation_risk_considered:Finding::Confirmed,
        verification_capacity_considered:Finding::Confirmed,purpose_confirmed:Finding::Confirmed,privacy_minimized:Finding::Confirmed};
    s.apply("C",5,Command::Verify{issue:"I".into(),basis:vec!["E".into()],note:"fixture".into(),checklist}).unwrap();
    s.apply("C",6,Command::Close).unwrap();s
}
#[test]
fn no_public_result_and_inaccessible_do_not_reopen(){
    let mut s=setup();
    for outcome in [SearchOutcome::NoPublicResult,SearchOutcome::Inaccessible]{
        let c=cur(&s);
        let v=challenge::submit(&mut s,"C",&c,review(outcome),Decision::RecordSearch,true).unwrap();
        assert_eq!(v.case.lifecycle(),Lifecycle::Resolved);
        assert_eq!(v.case.progress(Axis::Fact).percent(),Some(100.0));
    }
}
#[test]
fn material_found_alone_is_not_reassessment(){
    let mut s=setup();let c=cur(&s);
    let v=challenge::submit(&mut s,"C",&c,review(SearchOutcome::MaterialFound),Decision::RecordSearch,true).unwrap();
    assert_eq!(v.case.lifecycle(),Lifecycle::Resolved);
}
#[test]
fn human_reassessment_records_review_and_reopens_atomically(){
    let mut s=setup();let c=cur(&s);
    let v=challenge::submit(&mut s,"C",&c,review(SearchOutcome::MaterialFound),
        Decision::Reassess{reason:"New material requires review".into()},true).unwrap();
    assert_eq!(v.revision,c.revision+1);assert_eq!(v.case.lifecycle(),Lifecycle::Reopened);
    assert_eq!(v.case.issues().next().unwrap().state(),State::Unknown);
    assert_eq!(v.case.reviews().len(),1);
    assert_eq!(s.audit("C").unwrap().last().unwrap().action,"review");
}
#[test]
fn silence_cannot_be_reassessment_even_through_low_level_command(){
    let mut s=setup();let c=cur(&s);
    let d=Decision::Reassess{reason:"fixture".into()};
    assert!(matches!(challenge::submit(&mut s,"C",&c,review(SearchOutcome::NoPublicResult),d,true),Err(ChallengeError::InvalidReview)));
    assert!(matches!(s.apply_checked("C",&c,Command::Reassess{review:review(SearchOutcome::Inaccessible),note:"fixture".into()}),
        Err(StoreError::Core(Error::InvalidReview))));
    assert_eq!(s.get("C").unwrap().revision,c.revision);
}
#[test]
fn stale_revision_and_unconfirmed_review_cannot_write(){
    let mut s=setup();let c=cur(&s);
    assert!(matches!(challenge::submit(&mut s,"C",&c,review(SearchOutcome::MaterialFound),Decision::RecordSearch,false),
        Err(ChallengeError::ConfirmationRequired)));
    challenge::submit(&mut s,"C",&c,review(SearchOutcome::MaterialFound),Decision::RecordSearch,true).unwrap();
    assert!(matches!(challenge::submit(&mut s,"C",&c,review(SearchOutcome::MaterialFound),Decision::RecordSearch,true),
        Err(ChallengeError::Store(StoreError::StaleRevision{..}))));
}
#[test]
fn recreated_case_generation_is_rejected(){
    let mut s=setup();let c=cur(&s);
    s.delete_case("C",c.revision).unwrap();s.create("C","replacement fixture").unwrap();
    let fresh=cur(&s);
    let stale=Cursor{revision:fresh.revision,..c};
    assert!(matches!(s.apply_checked("C",&stale,Command::Review(review(SearchOutcome::MaterialFound))),Err(StoreError::StaleGeneration)));
}
#[test]
fn invalid_review_after_state_change_rolls_back(){
    let mut s=setup();let c=cur(&s);
    let mut r=review(SearchOutcome::MaterialFound);r.scope="".into();
    assert!(matches!(s.apply_checked("C",&c,Command::Reassess{review:r,note:"fixture".into()}),Err(StoreError::Core(Error::InvalidReview))));
    let v=s.get("C").unwrap();assert_eq!(v.revision,c.revision);assert_eq!(v.case.lifecycle(),Lifecycle::Resolved);
    assert!(v.case.reviews().is_empty());assert_eq!(s.audit("C").unwrap().len(),c.revision as usize);
}
#[test]
fn invalid_date_is_rejected(){
    let mut s=setup();let c=cur(&s);
    let mut r=review(SearchOutcome::MaterialFound);r.date="2026-02-29".into();
    assert!(matches!(challenge::submit(&mut s,"C",&c,r,Decision::RecordSearch,true),Err(ChallengeError::InvalidReview)));
}
