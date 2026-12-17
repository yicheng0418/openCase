use opencase_core::{Axis, Case, Direction, Evidence, Issue, Review, SearchOutcome};

fn main() -> Result<(), opencase_core::Error> {
    let mut case = Case::new("DEMO-001", "Synthetic public facility repair")?;
    case.add_issue(Issue::new("F1", "Was a repair notice issued?",
        "Reviewer confirms the dated synthetic notice", Axis::Fact, 1, 1)?)?;
    case.add_issue(Issue::new("D1", "Was repair completed?",
        "Reviewer confirms a completion record", Axis::Disposition, 1, 1)?)?;
    case.add_evidence(Evidence::new("E1", "synthetic:notice", "synthetic-origin-1", Direction::Supports)?)?;
    case.link_evidence("F1", "E1")?;
    case.accept_evidence("E1", "Synthetic test fixture")?;
    case.verify("F1", &["E1"], "Synthetic criterion met")?;
    case.record_review(Review { issue_id: "D1".into(), date: "2026-12-17".into(),
        scope: "Synthetic fixture only".into(), outcome: SearchOutcome::NoPublicResult })?;

    println!("{} | {} | {:?}", case.id(), case.title(), case.lifecycle());
    for axis in [Axis::Fact, Axis::Disposition] {
        let p = case.progress(axis);
        println!("{axis:?}: {:?}% ({}/{}, unknown={})", p.percent(),
            p.verified_weight, p.applicable_weight, p.unknown_count);
    }
    for issue in case.issues() {
        println!("{} {:?} — {}", issue.id(), issue.state(), issue.question());
    }
    println!("Demo data only. No external retrieval performed.");
    Ok(())
}
