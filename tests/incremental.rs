use opencase_core::{content::{self,Format},storage::{Store,incremental::{ChangeKind,CorrectionDecision,TrackerError}}};
fn material(fixture:&str,title:&str,statement:&str)->opencase_core::content::Anchor{
    let v=serde_json::json!({"version":1,"notices":[{"id":"N1","title":title,"statement":statement}]});
    content::parse(fixture,Format::NoticeJson,v.to_string().as_bytes()).unwrap().anchors().remove(0)
}
#[test]
fn detects_first_unchanged_and_changed_material(){
    let mut s=Store::open(":memory:").unwrap();let a=material("feed","notice","将完成整改。");
    let b=material("feed","notice","已完成整改。");
    let v={let mut t=s.incremental_tracker();t.observe(&t.cursor().unwrap(),"official",&a).unwrap()};
    assert_eq!(v.observations[0].change,ChangeKind::FirstSeen);assert_eq!(v.observations[0].version,1);
    let v={let mut t=s.incremental_tracker();t.observe(&t.cursor().unwrap(),"official",&a).unwrap()};
    assert_eq!(v.observations[0].change,ChangeKind::Unchanged);assert_eq!(v.observations[0].version,1);
    let v={let mut t=s.incremental_tracker();t.observe(&t.cursor().unwrap(),"official",&b).unwrap()};
    assert_eq!(v.observations[0].change,ChangeKind::Changed);assert_eq!(v.observations[0].version,2);
    assert_eq!(v.observations[0].previous_digest.as_deref(),Some(a.digest()));
}
#[test]
fn exact_cross_source_match_is_only_a_duplicate_candidate(){
    let mut s=Store::open(":memory:").unwrap();let a=material("official","same","将完成整改。");
    let b=material("media","same","将完成整改。");assert_eq!(a.digest(),b.digest());
    let v={let mut t=s.incremental_tracker();t.observe(&t.cursor().unwrap(),"official",&a).unwrap()};
    let v={let mut t=s.incremental_tracker();t.observe(&v.cursor,"media",&b).unwrap()};
    let d=v.observations[0].duplicate_of.as_ref().unwrap();
    assert_eq!(d.source_id,"official");assert_eq!(d.reference,a.reference());
    assert_eq!(v.observations[0].change,ChangeKind::FirstSeen);
}
#[test]
fn correction_requires_explicit_human_decision_and_does_not_change_case(){
    let mut s=Store::open(":memory:").unwrap();s.create("C","fixture").unwrap();
    let a=material("official","notice","将完成整改。");let b=material("official","notice","已完成整改。");
    let old={let mut t=s.incremental_tracker();t.observe(&t.cursor().unwrap(),"official",&a).unwrap().observations.remove(0)};
    let new={let mut t=s.incremental_tracker();t.observe(&t.cursor().unwrap(),"official",&b).unwrap().observations.remove(0)};
    let c=s.get("C").unwrap();
    {let mut t=s.incremental_tracker();
        assert!(matches!(t.review_correction(&t.cursor().unwrap(),new.id,old.id,CorrectionDecision::Confirmed,false),Err(TrackerError::ConfirmationRequired)));
        assert!(matches!(t.review_correction(&t.cursor().unwrap(),new.id,old.id,CorrectionDecision::Confirmed,true),Ok(_)));
        assert_eq!(t.corrections(10).unwrap()[0].decision,CorrectionDecision::Confirmed);}
    assert_eq!(s.get("C").unwrap().revision,c.revision);
}
#[test]
fn new_reference_correction_link_is_explicit_and_same_digest_rejected(){
    let mut s=Store::open(":memory:").unwrap();let a=material("official","notice","旧内容。");
    let same=material("media","notice","旧内容。");let b=material("official2","notice","正式更正后的内容。");
    let old={let mut t=s.incremental_tracker();t.observe(&t.cursor().unwrap(),"official",&a).unwrap().observations.remove(0)};
    let duplicate={let mut t=s.incremental_tracker();t.observe(&t.cursor().unwrap(),"media",&same).unwrap().observations.remove(0)};
    let new={let mut t=s.incremental_tracker();t.observe(&t.cursor().unwrap(),"official2",&b).unwrap().observations.remove(0)};
    let mut t=s.incremental_tracker();
    assert!(matches!(t.review_correction(&t.cursor().unwrap(),duplicate.id,old.id,CorrectionDecision::Confirmed,true),Err(TrackerError::SameMaterial)));
    let r=t.review_correction(&t.cursor().unwrap(),new.id,old.id,CorrectionDecision::Confirmed,true).unwrap();
    assert_eq!(r.superseded_observation_id,old.id);
    assert_eq!(r.correction_source_id,"official2");assert_eq!(r.superseded_source_id,"official");
}
#[test]
fn stale_cursor_and_batch_validation_roll_back(){
    let mut s=Store::open(":memory:").unwrap();let a=material("feed","a","将完成整改。");
    let mut t=s.incremental_tracker();let old=t.cursor().unwrap();
    assert!(matches!(t.observe_batch(&old,"official",&[a.clone(),a.clone()]),Err(TrackerError::InvalidInput)));
    assert_eq!(t.cursor().unwrap(),old);
    t.observe(&old,"official",&a).unwrap();
    assert!(matches!(t.observe(&old,"official",&a),Err(TrackerError::Stale)));
}
#[test]
fn persists_only_fingerprints_and_resumes_after_reopen(){
    let p=std::env::temp_dir().join(format!("opencase-incremental-{}-{}.sqlite",std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    let a=material("feed","sensitive title fixture","private body fixture");
    {let mut s=Store::open(&p).unwrap();let mut t=s.incremental_tracker();t.observe(&t.cursor().unwrap(),"official",&a).unwrap();}
    {let mut s=Store::open(&p).unwrap();let t=s.incremental_tracker();let snap=t.snapshot().unwrap();
        assert_eq!(snap.tracked_references,1);assert_eq!(snap.observations,1);
        let row=t.recent(10).unwrap().remove(0);assert_eq!(row.digest,a.digest());
        let encoded=serde_json::to_string(&row).unwrap();assert!(!encoded.contains("sensitive title fixture"));assert!(!encoded.contains("private body fixture"));
        let db=rusqlite::Connection::open(&p).unwrap();
        let raw:String=db.query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name='material_observation'",[],|r|r.get(0)).unwrap();
        assert!(!raw.contains("title"));assert!(!raw.contains("statement"));}
    std::fs::remove_file(p).unwrap();
}
#[test]
fn forgetting_reference_removes_tracker_history_and_linked_reviews(){
    let mut s=Store::open(":memory:").unwrap();let a=material("feed","notice","将完成整改。");
    let b=material("feed","notice","已完成整改。");
    let old={let mut t=s.incremental_tracker();t.observe(&t.cursor().unwrap(),"official",&a).unwrap().observations.remove(0)};
    let new={let mut t=s.incremental_tracker();t.observe(&t.cursor().unwrap(),"official",&b).unwrap().observations.remove(0)};
    {let mut t=s.incremental_tracker();t.review_correction(&t.cursor().unwrap(),new.id,old.id,CorrectionDecision::Confirmed,true).unwrap();}
    {let mut t=s.incremental_tracker();let c=t.cursor().unwrap();let next=t.forget_reference(&c,"official",a.reference()).unwrap();
        let snap=t.snapshot().unwrap();assert_eq!(snap.tracked_references,0);assert_eq!(snap.observations,0);
        assert_eq!(snap.correction_reviews,0);assert!(t.recent(10).unwrap().is_empty());assert!(next.revision>c.revision);}
}
#[test]
fn pruning_keeps_current_head_and_forget_is_required_for_full_erasure(){
    let p=std::env::temp_dir().join(format!("opencase-prune-{}-{}.sqlite",std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    let mut s=Store::open(&p).unwrap();let a=material("feed","notice","将完成整改。");
    let b=material("feed","notice","已完成整改。");
    let (old_id,cursor)={let mut t=s.incremental_tracker();
        let first=t.observe(&t.cursor().unwrap(),"official",&a).unwrap();
        let second=t.observe(&first.cursor,"official",&b).unwrap();
        (first.observations[0].id,second.cursor)};
    assert!(matches!(s.incremental_tracker().prune_before(&cursor,u64::MAX),Err(TrackerError::InvalidInput)));
    {let db=rusqlite::Connection::open(&p).unwrap();db.execute("UPDATE material_observation SET observed_at=0 WHERE id=?1",[old_id]).unwrap();}
    {let mut t=s.incremental_tracker();let result=t.prune_before(&cursor,1).unwrap();
        assert_eq!(result.deleted_observations,1);assert_eq!(t.recent(10).unwrap().len(),1);
        assert_eq!(t.snapshot().unwrap().history_floor,result.cursor.revision);
        assert_eq!(t.snapshot().unwrap().tracked_references,1);}
    drop(s);std::fs::remove_file(p).unwrap();
}

#[test]
fn dashboard_delta_detects_changes_and_requires_resync_after_prune(){
    let p=std::env::temp_dir().join(format!("opencase-delta-{}-{}.sqlite",std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    let mut s=Store::open(&p).unwrap();let a=material("feed","notice","将完成整改。");
    let b=material("feed","notice","已完成整改。");
    let (first,second,old_id)={let mut t=s.incremental_tracker();
        let first=t.observe(&t.cursor().unwrap(),"official",&a).unwrap();
        let second=t.observe(&first.cursor,"official",&b).unwrap();
        (first.cursor,second.cursor,first.observations[0].id)};
    {let t=s.incremental_tracker();let delta=t.delta_since(&first,10).unwrap();
        assert_eq!(delta.observations.len(),1);assert_eq!(delta.observations[0].change,ChangeKind::Changed);}
    {let db=rusqlite::Connection::open(&p).unwrap();db.execute("UPDATE material_observation SET observed_at=0 WHERE id=?1",[old_id]).unwrap();}
    {let mut t=s.incremental_tracker();let pruned=t.prune_before(&second,1).unwrap();
        assert!(pruned.deleted_observations>0);
        assert!(matches!(t.delta_since(&first,10),Err(TrackerError::HistoryGap)));
        assert!(t.delta_since(&pruned.cursor,10).unwrap().observations.is_empty());}
    drop(s);std::fs::remove_file(p).unwrap();
}

#[test]
fn dashboard_delta_paginates_observations_and_correction_events_without_loss(){
    let mut s=Store::open(":memory:").unwrap();let a=material("feed","notice","将完成整改。");
    let b=material("feed","notice","已完成整改。");
    let initial;
    let old={let mut t=s.incremental_tracker();initial=t.cursor().unwrap();
        t.observe(&initial,"official",&a).unwrap().observations.remove(0)};
    let new={let mut t=s.incremental_tracker();t.observe(&t.cursor().unwrap(),"official",&b).unwrap().observations.remove(0)};
    {let mut t=s.incremental_tracker();t.review_correction(&t.cursor().unwrap(),new.id,old.id,CorrectionDecision::Confirmed,true).unwrap();}
    let mut t=s.incremental_tracker();
    let page1=t.delta_since(&initial,1).unwrap();
    assert_eq!(page1.observations.len(),1);assert!(page1.has_more);
    let page2=t.delta_since(&page1.cursor,1).unwrap();
    assert_eq!(page2.observations.len(),1);assert!(page2.has_more);
    let page3=t.delta_since(&page2.cursor,1).unwrap();
    assert_eq!(page3.corrections.len(),1);assert!(!page3.has_more);
    assert_eq!(page3.cursor,t.cursor().unwrap());
}
