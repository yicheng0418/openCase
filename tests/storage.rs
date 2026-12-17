use opencase_core::*;
use opencase_core::storage::*;
use rusqlite::Connection;
use opencase_core::legal_guard::*;

fn admission() -> AdmissionRequest {
    AdmissionRequest { source: SourceKind::Synthetic, access: Access::Confirmed,
        purpose: Purpose::FixtureTesting, data_class: DataClass::NonPersonal,
        necessity: Finding::Confirmed, retention_days: 7 }
}
fn checklist() -> RdvpChecklist {
    RdvpChecklist { source_credibility: Finding::Confirmed, disputed_content_investigated: Finding::Confirmed,
        timeliness_checked: Finding::Confirmed, public_order_considered: Finding::Confirmed,
        reputation_risk_considered: Finding::Confirmed, verification_capacity_considered: Finding::Confirmed,
        purpose_confirmed: Finding::Confirmed, privacy_minimized: Finding::Confirmed }
}

fn issue() -> Issue {
    Issue::new("I", "Synthetic question", "Synthetic criterion", Axis::Fact, 1, 1).unwrap()
}
fn setup(s: &mut Store) {
    s.create("C", "Synthetic case").unwrap();
    s.apply("C", 1, Command::AddIssue(issue())).unwrap();
}
fn verified(s: &mut Store) {
    setup(s);
    s.apply("C", 2, Command::AddEvidence { evidence: Evidence::new("E", "synthetic:erase-marker",
        "origin", Direction::Supports).unwrap(), request: admission() }).unwrap();
    s.apply("C", 3, Command::Link { issue: "I".into(), evidence: "E".into() }).unwrap();
    s.apply("C", 4, Command::Accept { evidence: "E".into(), note: "fixture".into() }).unwrap();
    s.apply("C", 5, Command::Verify { issue: "I".into(), basis: vec!["E".into()],
        note: "synthetic:erase-marker".into(), checklist: checklist() }).unwrap();
    s.apply("C", 6, Command::Close).unwrap();
}

struct Temp(std::path::PathBuf);
impl Temp {
    fn new() -> Self {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        Self(std::env::temp_dir().join(format!("opencase-fixture-{}-{t}-{n}.sqlite", std::process::id())))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(format!("{}-journal", self.0.display()));
    }
}

#[test]
fn survives_close_and_reopen() {
    let path = Temp::new();
    { let mut s = Store::open(&path.0).unwrap(); verified(&mut s); }
    let s = Store::open(&path.0).unwrap();
    let v = s.get("C").unwrap();
    assert_eq!(v.revision, 7);
    assert_eq!(v.case.lifecycle(), Lifecycle::Resolved);
    assert_eq!(v.case.progress(Axis::Fact).percent(), Some(100.0));
    assert_eq!(s.list_ids().unwrap(), vec!["C".to_string()]);
    assert_eq!(s.audit("C").unwrap().len(), 7);
}

#[test]
fn rejects_stale_writes_between_connections() {
    let path = Temp::new();
    let mut a = Store::open(&path.0).unwrap();
    setup(&mut a);
    let mut b = Store::open(&path.0).unwrap();
    let old = b.get("C").unwrap().revision;
    a.apply("C", old, Command::Review(Review { issue_id: "I".into(),
        date: "2026-12-17".into(), scope: "fixture".into(), outcome: SearchOutcome::NoPublicResult })).unwrap();
    assert!(matches!(b.apply("C", old, Command::Close),
        Err(StoreError::StaleRevision { expected: 2, actual: 3 })));
    assert_eq!(b.audit("C").unwrap().len(), 3);
    assert_eq!(b.get("C").unwrap().case.issues().next().unwrap().state(), State::Unknown);
}

#[test]
fn core_rejection_leaves_state_and_audit_unchanged() {
    let mut s = Store::open(":memory:").unwrap();
    setup(&mut s);
    assert!(matches!(s.apply("C", 2, Command::Close), Err(StoreError::Core(Error::NotReady))));
    assert_eq!(s.get("C").unwrap().revision, 2);
    assert_eq!(s.audit("C").unwrap().len(), 2);
}

#[test]
fn audit_failure_rolls_back_snapshot() {
    let path = Temp::new();
    let mut s = Store::open(&path.0).unwrap();
    setup(&mut s);
    let raw = Connection::open(&path.0).unwrap();
    raw.execute_batch("CREATE TRIGGER reject_audit BEFORE INSERT ON audit_event
        BEGIN SELECT RAISE(ABORT, 'fixture'); END;").unwrap();
    let result = s.apply("C", 2, Command::MarkUnverified {
        issue: "I".into(), state: State::Partial, note: "fixture".into() });
    assert!(matches!(result, Err(StoreError::Sql(_))));
    let v = s.get("C").unwrap();
    assert_eq!(v.revision, 2);
    assert_eq!(v.case.issues().next().unwrap().state(), State::Unknown);
    assert_eq!(s.audit("C").unwrap().len(), 2);
}

#[test]
fn erasing_evidence_removes_payload_and_reopens() {
    let path = Temp::new();
    let mut s = Store::open(&path.0).unwrap();
    verified(&mut s);
    s.apply("C", 7, Command::Review(Review { issue_id: "I".into(), date: "2026-12-17".into(),
        scope: "synthetic:erase-marker".into(), outcome: SearchOutcome::MaterialFound })).unwrap();
    let v = s.apply("C", 8, Command::EraseEvidence { evidence: "E".into() }).unwrap();
    assert_eq!(v.case.lifecycle(), Lifecycle::Reopened);
    assert_eq!(v.case.progress(Axis::Fact).percent(), Some(0.0));
    assert!(v.case.reviews().is_empty());
    let raw = Connection::open(&path.0).unwrap();
    let payload: String = raw.query_row("SELECT payload FROM case_state WHERE id='C'", [], |r| r.get(0)).unwrap();
    assert!(!payload.contains("synthetic:erase-marker"));
    let json: serde_json::Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(json["evidence"].as_array().unwrap().len(), 0);
    assert_eq!(json["issues"][0]["linked"].as_array().unwrap().len(), 0);
    assert_eq!(s.audit("C").unwrap().last().unwrap().action, "erase_evidence");
    assert!(matches!(s.apply("C", 9, Command::Close), Err(StoreError::Core(Error::NotReady))));
}

#[test]
fn deletion_removes_case_and_associated_audit() {
    let mut s = Store::open(":memory:").unwrap();
    setup(&mut s);
    assert!(matches!(s.delete_case("C", 1), Err(StoreError::StaleRevision { .. })));
    s.delete_case("C", 2).unwrap();
    assert!(matches!(s.get("C"), Err(StoreError::MissingCase)));
    assert!(s.list_ids().unwrap().is_empty());
    assert!(s.audit("C").unwrap().is_empty());
}

#[test]
fn unsupported_schema_version_rejected() {
    let path = Temp::new();
    { let raw = Connection::open(&path.0).unwrap(); raw.execute_batch("PRAGMA user_version=99").unwrap(); }
    assert!(matches!(Store::open(&path.0), Err(StoreError::UnsupportedVersion(99))));
}

#[test]
fn inconsistent_saved_state_is_rejected_on_read() {
    let path = Temp::new();
    let mut s = Store::open(&path.0).unwrap();
    setup(&mut s);
    let raw = Connection::open(&path.0).unwrap();
    raw.execute("UPDATE case_state SET payload=json_set(payload,'$.lifecycle','Resolved') WHERE id='C'", []).unwrap();
    assert!(matches!(s.get("C"), Err(StoreError::InvalidSnapshot)));
}

#[test]
fn copied_verified_issue_cannot_bypass_review_in_another_case() {
    let mut s = Store::open(":memory:").unwrap();
    verified(&mut s);
    let v = s.get("C").unwrap();
    let copied = v.case.issues().next().unwrap().clone();
    s.create("C2", "Another synthetic case").unwrap();
    assert!(matches!(s.apply("C2", 1, Command::AddIssue(copied)),
        Err(StoreError::Core(Error::InvalidInput))));
    assert_eq!(s.get("C2").unwrap().revision, 1);
    assert_eq!(s.audit("C2").unwrap().len(), 1);
}

#[test]
fn unapproved_ingestion_is_transactionally_blocked() {
    let mut s = Store::open(":memory:").unwrap();
    setup(&mut s);
    let mut request = admission();
    request.source = SourceKind::PublicWeb;
    let e = Evidence::new("E", "https://example.invalid", "origin", Direction::Supports).unwrap();
    assert!(matches!(s.apply("C", 2, Command::AddEvidence { evidence: e, request }),
        Err(StoreError::Policy(PolicyError::UnsupportedSource))));
    assert_eq!(s.get("C").unwrap().revision, 2);
    assert_eq!(s.audit("C").unwrap().len(), 2);
}

#[test]
fn incomplete_rdvp_prevents_completion() {
    let mut s = Store::open(":memory:").unwrap();
    setup(&mut s);
    s.apply("C", 2, Command::AddEvidence { evidence: Evidence::new("E", "synthetic:sample",
        "origin", Direction::Supports).unwrap(), request: admission() }).unwrap();
    s.apply("C", 3, Command::Link { issue: "I".into(), evidence: "E".into() }).unwrap();
    s.apply("C", 4, Command::Accept { evidence: "E".into(), note: "fixture".into() }).unwrap();
    let mut review = checklist();
    review.timeliness_checked = Finding::Unknown;
    assert!(matches!(s.apply("C", 5, Command::Verify { issue: "I".into(), basis: vec!["E".into()],
        note: "fixture".into(), checklist: review }), Err(StoreError::Policy(PolicyError::IncompleteReview))));
    assert_eq!(s.get("C").unwrap().case.progress(Axis::Fact).percent(), Some(0.0));
    assert_eq!(s.audit("C").unwrap().len(), 5);
}

#[test]
fn expired_evidence_blocks_read_and_requires_purge() {
    let path = Temp::new();
    let mut s = Store::open(&path.0).unwrap();
    verified(&mut s);
    let raw = Connection::open(&path.0).unwrap();
    // Simulate passage of time with an internally consistent historical record.
    raw.execute("UPDATE case_state SET payload=json_set(payload,'$.evidence[0].admission.admitted_at',0,
        '$.evidence[0].admission.expires_at',604800) WHERE id='C'", []).unwrap();
    assert!(matches!(s.get("C"), Err(StoreError::RetentionReviewRequired)));
    assert!(matches!(s.apply("C", 7, Command::Close), Err(StoreError::RetentionReviewRequired)));
    let v = s.apply("C", 7, Command::PurgeExpired).unwrap();
    assert_eq!(v.case.lifecycle(), Lifecycle::Reopened);
    assert_eq!(v.case.progress(Axis::Fact).percent(), Some(0.0));
    assert_eq!(s.audit("C").unwrap().last().unwrap().action, "erase_evidence");
}

#[test]
fn legacy_snapshot_is_not_silently_grandfathered() {
    let path = Temp::new();
    let mut s = Store::open(&path.0).unwrap();
    verified(&mut s);
    let raw = Connection::open(&path.0).unwrap();
    raw.execute("UPDATE case_state SET payload=json_remove(json_set(payload,'$.version',1),
        '$.evidence[0].admission','$.issues[0].rdvp') WHERE id='C'", []).unwrap();
    assert!(matches!(s.get("C"), Err(StoreError::RetentionReviewRequired)));
    let v = s.apply("C", 7, Command::PurgeExpired).unwrap();
    assert_eq!(v.case.lifecycle(), Lifecycle::Reopened);
    assert_eq!(v.revision, 8);
}
