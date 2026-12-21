//! Deterministic domain model and local SQLite workspace. No network or AI.
//! Verification decisions are supplied by a reviewer, not inferred from search silence.

use std::collections::{BTreeMap, BTreeSet};

pub mod storage;
pub mod legal_guard;
pub mod adapter;
pub mod context;
pub mod source_gateway;
pub mod content;
pub mod identity;
pub mod semantic;
pub mod graph;
pub mod challenge;
pub mod history;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Axis { Fact, Disposition }

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum State { Unknown, Open, Partial, Verified, NotApplicable }

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Lifecycle { Open, Resolved, Reopened }

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SearchOutcome { MaterialFound, NoPublicResult, Inaccessible }

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum EvidenceStatus { Pending, Accepted, Withdrawn }

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Direction { Supports, Refutes }

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    InvalidInput, DuplicateId, UnknownIssue, UnknownEvidence,
    EvidenceNotAccepted, EvidenceNotLinked, InsufficientIndependentSources,
    ConflictingEvidence, InvalidTransition, NotReady, InvalidReview,
}

#[derive(Debug, Clone)]
pub struct Evidence {
    id: String,
    source_ref: String,
    origin_group: String,
    direction: Direction,
    status: EvidenceStatus,
    admission: Option<legal_guard::AdmissionRecord>,
}

impl Evidence {
    /// source_ref is a minimal reference, not a copied article or personal dossier.
    pub fn new(id: &str, source_ref: &str, origin_group: &str, direction: Direction) -> Result<Self, Error> {
        if [id, source_ref, origin_group].iter().any(|s| s.trim().is_empty()) {
            return Err(Error::InvalidInput);
        }
        Ok(Self { id: id.into(), source_ref: source_ref.into(),
            origin_group: origin_group.into(), direction, status: EvidenceStatus::Pending, admission: None })
    }
    pub fn id(&self) -> &str { &self.id }
    pub fn source_ref(&self) -> &str { &self.source_ref }
    pub fn status(&self) -> EvidenceStatus { self.status }
}

#[derive(Debug, Clone)]
pub struct Issue {
    id: String,
    question: String,
    criterion: String,
    axis: Axis,
    weight: u32,
    min_origins: usize,
    state: State,
    linked: BTreeSet<String>,
    accepted_basis: BTreeSet<String>,
    decision_note: Option<String>,
    rdvp: Option<legal_guard::RdvpRecord>,
}

impl Issue {
    pub fn new(id: &str, question: &str, criterion: &str, axis: Axis,
               weight: u32, min_origins: usize) -> Result<Self, Error> {
        if [id, question, criterion].iter().any(|s| s.trim().is_empty()) ||
            weight == 0 || min_origins == 0 {
            return Err(Error::InvalidInput);
        }
        Ok(Self { id: id.into(), question: question.into(), criterion: criterion.into(),
            axis, weight, min_origins, state: State::Unknown, linked: BTreeSet::new(),
            accepted_basis: BTreeSet::new(), decision_note: None, rdvp: None })
    }
    pub fn id(&self) -> &str { &self.id }
    pub fn question(&self) -> &str { &self.question }
    pub fn criterion(&self) -> &str { &self.criterion }
    pub fn state(&self) -> State { self.state }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub verified_weight: u64,
    pub applicable_weight: u64,
    pub unknown_count: usize,
    pub not_applicable_count: usize,
}
impl Progress {
    pub fn percent(&self) -> Option<f64> {
        (self.applicable_weight != 0)
            .then(|| 100.0 * self.verified_weight as f64 / self.applicable_weight as f64)
    }
}

#[derive(Debug, Clone)]
pub struct Review {
    pub issue_id: String,
    pub date: String,
    pub scope: String,
    pub outcome: SearchOutcome,
}

#[derive(Debug)]
pub struct Case {
    id: String,
    title: String,
    lifecycle: Lifecycle,
    issues: BTreeMap<String, Issue>,
    evidence: BTreeMap<String, Evidence>,
    reviews: Vec<Review>,
}

impl Case {
    pub fn new(id: &str, title: &str) -> Result<Self, Error> {
        if id.trim().is_empty() || title.trim().is_empty() { return Err(Error::InvalidInput); }
        Ok(Self { id: id.into(), title: title.into(), lifecycle: Lifecycle::Open,
            issues: BTreeMap::new(), evidence: BTreeMap::new(), reviews: Vec::new() })
    }
    pub fn id(&self) -> &str { &self.id }
    pub fn title(&self) -> &str { &self.title }
    pub fn lifecycle(&self) -> Lifecycle { self.lifecycle }
    pub fn issues(&self) -> impl Iterator<Item = &Issue> { self.issues.values() }
    pub fn reviews(&self) -> &[Review] { &self.reviews }

    fn reopen_if_resolved(&mut self) {
        if self.lifecycle == Lifecycle::Resolved { self.lifecycle = Lifecycle::Reopened; }
    }

    pub fn add_issue(&mut self, issue: Issue) -> Result<(), Error> {
        if self.issues.contains_key(&issue.id) { return Err(Error::DuplicateId); }
        // A cloned decision from another case cannot act as a new issue.
        if issue.state != State::Unknown || !issue.linked.is_empty() ||
            !issue.accepted_basis.is_empty() || issue.decision_note.is_some() || issue.rdvp.is_some() {
            return Err(Error::InvalidInput);
        }
        self.issues.insert(issue.id.clone(), issue);
        self.reopen_if_resolved();
        Ok(())
    }

    pub fn add_evidence(&mut self, evidence: Evidence) -> Result<(), Error> {
        if self.evidence.contains_key(&evidence.id) { return Err(Error::DuplicateId); }
        if evidence.status != EvidenceStatus::Pending || evidence.admission.is_some() { return Err(Error::InvalidInput); }
        self.evidence.insert(evidence.id.clone(), evidence);
        Ok(())
    }

    /// Explicit reviewer decision; this does not certify legal admissibility.
    pub fn accept_evidence(&mut self, id: &str, reviewer_note: &str) -> Result<(), Error> {
        if reviewer_note.trim().is_empty() { return Err(Error::InvalidInput); }
        let e = self.evidence.get_mut(id).ok_or(Error::UnknownEvidence)?;
        if e.status != EvidenceStatus::Pending { return Err(Error::InvalidTransition); }
        e.status = EvidenceStatus::Accepted;
        // An accepted, linked counterexample invalidates prior verification.
        let refuting = e.direction == Direction::Refutes;
        let mut changed = false;
        if refuting {
            for issue in self.issues.values_mut() {
                if issue.linked.contains(id) && issue.state == State::Verified {
                    issue.state = State::Unknown;
                    issue.accepted_basis.clear();
        issue.rdvp = None;
                    issue.decision_note = None;
                    changed = true;
                }
            }
        }
        if changed { self.reopen_if_resolved(); }
        Ok(())
    }

    pub fn link_evidence(&mut self, issue_id: &str, evidence_id: &str) -> Result<(), Error> {
        let e = self.evidence.get(evidence_id).ok_or(Error::UnknownEvidence)?;
        let conflicts = e.direction == Direction::Refutes && e.status == EvidenceStatus::Accepted;
        let issue = self.issues.get_mut(issue_id).ok_or(Error::UnknownIssue)?;
        let inserted = issue.linked.insert(evidence_id.into());
        if inserted && conflicts && issue.state == State::Verified {
            issue.state = State::Unknown;
            issue.accepted_basis.clear();
        issue.rdvp = None;
            issue.decision_note = None;
            self.reopen_if_resolved();
        }
        Ok(())
    }

    /// Search observations are deliberately independent of factual and disposition states.
    pub fn record_review(&mut self, review: Review) -> Result<(), Error> {
        if !self.issues.contains_key(&review.issue_id) { return Err(Error::UnknownIssue); }
        if review.date.trim().is_empty() || review.scope.trim().is_empty() {
            return Err(Error::InvalidReview);
        }
        self.reviews.push(review);
        Ok(())
    }

    /// A reviewer may record an open, partial, or unknown state; never via search silence alone.
    pub fn mark_unverified(&mut self, id: &str, state: State, note: &str) -> Result<(), Error> {
        if !matches!(state, State::Unknown | State::Open | State::Partial) || note.trim().is_empty() {
            return Err(Error::InvalidTransition);
        }
        let issue = self.issues.get_mut(id).ok_or(Error::UnknownIssue)?;
        issue.state = state;
        issue.accepted_basis.clear();
        issue.rdvp = None;
        issue.decision_note = Some(note.into());
        self.reopen_if_resolved();
        Ok(())
    }

    /// Requires an explicit applicability decision, not absence of evidence.
    pub fn mark_not_applicable(&mut self, id: &str, rationale: &str) -> Result<(), Error> {
        if rationale.trim().is_empty() { return Err(Error::InvalidInput); }
        let issue = self.issues.get_mut(id).ok_or(Error::UnknownIssue)?;
        issue.state = State::NotApplicable;
        issue.accepted_basis.clear();
        issue.rdvp = None;
        issue.decision_note = Some(rationale.into());
        self.reopen_if_resolved();
        Ok(())
    }

    /// Verification is a manual attestation to the criterion, with accepted supporting references.
    /// Unresolved accepted counterevidence blocks verification.
    pub fn verify(&mut self, id: &str, basis: &[&str], note: &str) -> Result<(), Error> {
        if note.trim().is_empty() || basis.is_empty() { return Err(Error::InvalidInput); }
        let issue = self.issues.get(id).ok_or(Error::UnknownIssue)?;
        let mut accepted = BTreeSet::new();
        for key in basis {
            if !issue.linked.contains(*key) { return Err(Error::EvidenceNotLinked); }
            let e = self.evidence.get(*key).ok_or(Error::UnknownEvidence)?;
            if e.status != EvidenceStatus::Accepted || e.direction != Direction::Supports {
                return Err(Error::EvidenceNotAccepted);
            }
            accepted.insert((*key).to_string());
        }
        if issue.linked.iter().any(|key| self.evidence.get(key).is_some_and(
            |e| e.status == EvidenceStatus::Accepted && e.direction == Direction::Refutes)) {
            return Err(Error::ConflictingEvidence);
        }
        if graph::group_count(accepted.iter().map(|k| &self.evidence[k])) < issue.min_origins { return Err(Error::InsufficientIndependentSources); }
        let issue = self.issues.get_mut(id).ok_or(Error::UnknownIssue)?;
        issue.state = State::Verified;
        issue.accepted_basis = accepted;
        issue.rdvp = None;
        issue.decision_note = Some(note.into());
        Ok(())
    }

    /// Invalidated source evidence must stop supporting completed items.
    /// Withdrawal is not physical deletion; retention/deletion is deferred to storage layer.
    pub fn withdraw_evidence(&mut self, id: &str, reason: &str) -> Result<(), Error> {
        if reason.trim().is_empty() { return Err(Error::InvalidInput); }
        let e = self.evidence.get_mut(id).ok_or(Error::UnknownEvidence)?;
        if e.status == EvidenceStatus::Withdrawn { return Err(Error::InvalidTransition); }
        e.status = EvidenceStatus::Withdrawn;
        let mut changed = false;
        for issue in self.issues.values_mut() {
            if issue.accepted_basis.contains(id) {
                issue.state = State::Unknown;
                issue.accepted_basis.clear();
        issue.rdvp = None;
                issue.decision_note = Some(reason.into());
                changed = true;
            }
        }
        if changed { self.reopen_if_resolved(); }
        Ok(())
    }

    pub fn progress(&self, axis: Axis) -> Progress {
        let mut p = Progress { verified_weight: 0, applicable_weight: 0,
            unknown_count: 0, not_applicable_count: 0 };
        for i in self.issues.values().filter(|i| i.axis == axis) {
            if i.state == State::NotApplicable { p.not_applicable_count += 1; continue; }
            p.applicable_weight += u64::from(i.weight);
            if i.state == State::Verified { p.verified_weight += u64::from(i.weight); }
            if i.state == State::Unknown { p.unknown_count += 1; }
        }
        p
    }

    /// At least one applicable verified issue and no applicable incomplete issue.
    /// Explicit closure; 100% of an empty set does not count.
    pub fn close(&mut self) -> Result<(), Error> {
        if !self.issues.values().any(|i| i.state == State::Verified) ||
            self.issues.values().any(|i| !matches!(i.state, State::Verified | State::NotApplicable)) {
            return Err(Error::NotReady);
        }
        self.lifecycle = Lifecycle::Resolved;
        Ok(())
    }
}
