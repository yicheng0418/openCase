use opencase_core::*;

fn issue(id: &str, axis: Axis, min: usize) -> Issue {
    Issue::new(id, "Synthetic question", "Synthetic acceptance criterion", axis, 1, min).unwrap()
}
fn evidence(c: &mut Case, issue: &str, id: &str, origin: &str, direction: Direction) {
    c.add_evidence(Evidence::new(id, &format!("synthetic:{id}"), origin, direction).unwrap()).unwrap();
    c.link_evidence(issue, id).unwrap();
    c.accept_evidence(id, "Fixture review").unwrap();
}
fn case() -> Case { Case::new("C", "Synthetic case").unwrap() }

#[test]
fn empty_is_not_complete() {
    let mut c = case();
    assert_eq!(c.progress(Axis::Fact).percent(), None);
    assert_eq!(c.close(), Err(Error::NotReady));
}
#[test]
fn no_search_result_does_not_change_state() {
    let mut c = case();
    c.add_issue(issue("I", Axis::Disposition, 1)).unwrap();
    for outcome in [SearchOutcome::NoPublicResult, SearchOutcome::Inaccessible] {
        c.record_review(Review { issue_id: "I".into(), date: "2026-12-17".into(),
            scope: "Fixture scope".into(), outcome }).unwrap();
    }
    assert_eq!(c.issues().next().unwrap().state(), State::Unknown);
    assert_eq!(c.close(), Err(Error::NotReady));
}
#[test]
fn duplicate_reposts_are_not_independent() {
    let mut c = case();
    c.add_issue(issue("I", Axis::Fact, 2)).unwrap();
    evidence(&mut c, "I", "E1", "same", Direction::Supports);
    evidence(&mut c, "I", "E2", "same", Direction::Supports);
    assert_eq!(c.verify("I", &["E1", "E2"], "Review"), Err(Error::InsufficientIndependentSources));
    evidence(&mut c, "I", "E3", "other", Direction::Supports);
    c.verify("I", &["E1", "E3"], "Review").unwrap();
}
#[test]
fn fact_and_disposition_progress_are_independent() {
    let mut c = case();
    c.add_issue(issue("F", Axis::Fact, 1)).unwrap();
    c.add_issue(issue("D", Axis::Disposition, 1)).unwrap();
    evidence(&mut c, "F", "E", "O", Direction::Supports);
    c.verify("F", &["E"], "Review").unwrap();
    assert_eq!(c.progress(Axis::Fact).percent(), Some(100.0));
    assert_eq!(c.progress(Axis::Disposition).percent(), Some(0.0));
    assert_eq!(c.close(), Err(Error::NotReady));
}
#[test]
fn closure_then_withdrawal_reopens() {
    let mut c = case();
    c.add_issue(issue("I", Axis::Fact, 1)).unwrap();
    evidence(&mut c, "I", "E", "O", Direction::Supports);
    c.verify("I", &["E"], "Review").unwrap();
    c.close().unwrap();
    c.withdraw_evidence("E", "Fixture correction").unwrap();
    assert_eq!(c.lifecycle(), Lifecycle::Reopened);
    assert_eq!(c.progress(Axis::Fact).percent(), Some(0.0));
    assert_eq!(c.close(), Err(Error::NotReady));
}
#[test]
fn counterevidence_reopens_and_blocks_verification() {
    let mut c = case();
    c.add_issue(issue("I", Axis::Fact, 1)).unwrap();
    evidence(&mut c, "I", "E", "O", Direction::Supports);
    c.verify("I", &["E"], "Review").unwrap();
    c.close().unwrap();
    evidence(&mut c, "I", "R", "O2", Direction::Refutes);
    assert_eq!(c.lifecycle(), Lifecycle::Reopened);
    assert_eq!(c.verify("I", &["E"], "Review"), Err(Error::ConflictingEvidence));
}
#[test]
fn accepted_counterevidence_linked_later_also_reopens() {
    let mut c = case();
    c.add_issue(issue("I", Axis::Fact, 1)).unwrap();
    evidence(&mut c, "I", "E", "O", Direction::Supports);
    c.verify("I", &["E"], "Review").unwrap();
    c.close().unwrap();
    c.add_evidence(Evidence::new("R", "synthetic:refutation", "O2", Direction::Refutes).unwrap()).unwrap();
    c.accept_evidence("R", "Fixture review").unwrap();
    c.link_evidence("I", "R").unwrap();
    assert_eq!(c.lifecycle(), Lifecycle::Reopened);
}
#[test]
fn new_issue_reopens_and_changes_denominator() {
    let mut c = case();
    c.add_issue(issue("I", Axis::Fact, 1)).unwrap();
    evidence(&mut c, "I", "E", "O", Direction::Supports);
    c.verify("I", &["E"], "Review").unwrap();
    c.close().unwrap();
    c.add_issue(issue("I2", Axis::Fact, 1)).unwrap();
    assert_eq!(c.lifecycle(), Lifecycle::Reopened);
    assert_eq!(c.progress(Axis::Fact).percent(), Some(50.0));
}
#[test]
fn pending_or_unlinked_evidence_cannot_verify() {
    let mut c = case();
    c.add_issue(issue("I", Axis::Fact, 1)).unwrap();
    c.add_evidence(Evidence::new("E", "synthetic:source", "O", Direction::Supports).unwrap()).unwrap();
    assert_eq!(c.verify("I", &["E"], "Review"), Err(Error::EvidenceNotLinked));
    c.link_evidence("I", "E").unwrap();
    assert_eq!(c.verify("I", &["E"], "Review"), Err(Error::EvidenceNotAccepted));
}
#[test]
fn not_applicable_requires_rationale_and_is_not_completion() {
    let mut c = case();
    c.add_issue(issue("I", Axis::Fact, 1)).unwrap();
    assert_eq!(c.mark_not_applicable("I", ""), Err(Error::InvalidInput));
    c.mark_not_applicable("I", "Not within fixture scope").unwrap();
    assert_eq!(c.progress(Axis::Fact).percent(), None);
    assert_eq!(c.close(), Err(Error::NotReady));
}
#[test]
fn duplicate_ids_and_zero_weights_are_rejected() {
    let mut c = case();
    c.add_issue(issue("I", Axis::Fact, 1)).unwrap();
    assert_eq!(c.add_issue(issue("I", Axis::Fact, 1)), Err(Error::DuplicateId));
    assert!(Issue::new("I", "Q", "Criterion", Axis::Fact, 0, 1).is_err());
}

#[test]
fn same_reference_cannot_inflate_declared_groups() {
    let mut c=case();c.add_issue(issue("I",Axis::Fact,2)).unwrap();
    for (id,origin) in [("E1","one"),("E2","two")] {
        c.add_evidence(Evidence::new(id,"synthetic:same",origin,Direction::Supports).unwrap()).unwrap();
        c.link_evidence("I",id).unwrap();c.accept_evidence(id,"fixture").unwrap();
    }
    assert_eq!(c.verify("I",&["E1","E2"],"fixture"),Err(Error::InsufficientIndependentSources));
}
