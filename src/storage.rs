//! Versioned, transactional local storage. No historical content snapshots.
//! This is a prototype for synthetic or authorized fixtures, not a compliance certification.

use super::*;
use crate::legal_guard::{self, AdmissionRequest, AdmissionRecord, RdvpChecklist, RdvpRecord, PolicyError};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::{path::Path, time::Duration};

pub mod scheduler;
pub mod incremental;

const VERSION: i64 = 6;
const SNAPSHOT_VERSION: u32 = 2;

#[derive(Debug)]
pub enum StoreError {
    Sql(rusqlite::Error),
    Codec(serde_json::Error),
    Core(Error),
    UnsupportedVersion(i64),
    InvalidSnapshot,
    MissingCase,
    DuplicateCase,
    StaleRevision { expected: i64, actual: i64 },
    RevisionOverflow,
    StaleGeneration,
    UnsupportedJournal,
    Policy(PolicyError),
    RetentionReviewRequired,
}
impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self { Self::Sql(e) }
}
impl From<serde_json::Error> for StoreError {
    fn from(e: serde_json::Error) -> Self { Self::Codec(e) }
}
impl From<PolicyError> for StoreError {
    fn from(e: PolicyError) -> Self { Self::Policy(e) }
}
impl From<Error> for StoreError {
    fn from(e: Error) -> Self { Self::Core(e) }
}

#[derive(Debug)]
pub struct VersionedCase {
    pub revision: i64,
    pub case: Case,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    pub revision: i64,
    pub action: String,
    pub recorded_at: String,
}

/// Typed operations only; callers cannot overwrite a whole snapshot.
#[derive(Debug)]
pub enum Command {
    AddIssue(Issue),
    AddEvidence { evidence: Evidence, request: AdmissionRequest },
    Link { issue: String, evidence: String },
    Accept { evidence: String, note: String },
    Verify { issue: String, basis: Vec<String>, note: String, checklist: RdvpChecklist },
    MarkUnverified { issue: String, state: State, note: String },
    NotApplicable { issue: String, rationale: String },
    Review(Review),
    Reassess { review: Review, note: String },
    Withdraw { evidence: String, reason: String },
    EraseEvidence { evidence: String },
    PurgeExpired,
    Close,
}
impl Command {
    fn action(&self) -> &'static str {
        match self {
            Self::AddIssue(_) => "add_issue",
            Self::AddEvidence { .. } => "add_evidence",
            Self::Link { .. } => "link",
            Self::Accept { .. } => "accept",
            Self::Verify { .. } => "verify",
            Self::MarkUnverified { .. } => "mark_unverified",
            Self::NotApplicable { .. } => "not_applicable",
            Self::Review(_) | Self::Reassess { .. } => "review",
            Self::Withdraw { .. } => "withdraw",
            Self::EraseEvidence { .. } | Self::PurgeExpired => "erase_evidence",
            Self::Close => "close",
        }
    }
    fn apply(self, c: &mut Case, now: u64) -> Result<(), StoreError> {
        let result = match self {
            Self::AddIssue(i) => c.add_issue(i),
            Self::AddEvidence { evidence, request } => {
                let record = legal_guard::admit(&evidence.source_ref, &request, now)?;
                let id = evidence.id.clone();
                c.add_evidence(evidence)?;
                c.evidence.get_mut(&id).ok_or(Error::UnknownEvidence)?.admission = Some(record);
                Ok(())
            }
            Self::Link { issue, evidence } => c.link_evidence(&issue, &evidence),
            Self::Accept { evidence, note } => c.accept_evidence(&evidence, &note),
            Self::Verify { issue, basis, note, checklist } => {
                let record = legal_guard::review(checklist, now)?;
                let ids: Vec<&str> = basis.iter().map(String::as_str).collect();
                c.verify(&issue, &ids, &note)?;
                c.issues.get_mut(&issue).ok_or(Error::UnknownIssue)?.rdvp = Some(record);
                Ok(())
            }
            Self::MarkUnverified { issue, state, note } => c.mark_unverified(&issue, state, &note),
            Self::NotApplicable { issue, rationale } => c.mark_not_applicable(&issue, &rationale),
            Self::Review(r) => c.record_review(r),
            Self::Reassess { review, note } => {
                // Search silence or denied access cannot trigger this operation.
                if review.outcome != SearchOutcome::MaterialFound {
                    return Err(Error::InvalidReview.into());
                }
                c.mark_unverified(&review.issue_id, State::Unknown, &note)?;
                c.record_review(review)
            }
            Self::Withdraw { evidence, reason } => c.withdraw_evidence(&evidence, &reason),
            Self::EraseEvidence { evidence } => erase_evidence(c, &evidence),
            Self::PurgeExpired => {
                let expired: Vec<String> = c.evidence.values().filter(|e| !is_current(e, now))
                    .map(|e| e.id.clone()).collect();
                for id in expired { erase_evidence(c, &id)?; }
                // A legacy decision without the structured review cannot remain verified.
                let legacy: Vec<String> = c.issues.values().filter(|i| i.state == State::Verified && i.rdvp.is_none())
                    .map(|i| i.id.clone()).collect();
                for id in legacy { c.mark_unverified(&id, State::Unknown, "Legacy review requires reassessment")?; }
                Ok(())
            }
            Self::Close => c.close(),
        };
        Ok(result?)
    }
}

/// Conservative erasure: remove the evidence and all its links; invalidate
/// affected decisions and remove review free text for those issues.
/// Other free-text fields may still contain copies, requiring separate review.
fn erase_evidence(c: &mut Case, id: &str) -> Result<(), Error> {
    if c.evidence.remove(id).is_none() { return Err(Error::UnknownEvidence); }
    let mut affected = BTreeSet::new();
    for issue in c.issues.values_mut() {
        let linked = issue.linked.remove(id);
        let basis = issue.accepted_basis.contains(id);
        if linked || basis {
            issue.accepted_basis.clear();
            issue.rdvp = None;
            issue.decision_note = None;
            issue.state = State::Unknown;
            affected.insert(issue.id.clone());
        }
    }
    if !affected.is_empty() {
        c.reviews.retain(|r| !affected.contains(&r.issue_id));
        c.reopen_if_resolved();
    }
    Ok(())
}

pub struct Store { conn: Connection }

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let mut conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "secure_delete", "ON")?;
        let mode: String = conn.query_row("PRAGMA journal_mode=DELETE", [], |r| r.get(0))?;
        if mode != "delete" && mode != "memory" { return Err(StoreError::UnsupportedJournal); }
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version == 0 {
            let objects: i64 = tx.query_row(
                "SELECT count(*) FROM sqlite_master WHERE name NOT LIKE 'sqlite_%'", [], |r| r.get(0))?;
            if objects != 0 { return Err(StoreError::UnsupportedVersion(version)); }
            tx.execute_batch(include_str!("../migrations/001_initial.sql"))?;
            tx.execute_batch(include_str!("../migrations/002_identity.sql"))?;
            tx.execute_batch(include_str!("../migrations/003_candidate_origin.sql"))?;
        } else if version == 1 {
            tx.execute_batch(include_str!("../migrations/002_identity.sql"))?;
            tx.execute_batch(include_str!("../migrations/003_candidate_origin.sql"))?;
        } else if version == 2 {
            tx.execute_batch(include_str!("../migrations/003_candidate_origin.sql"))?;
        } else if version != 3 && version != 4 && version != 5 && version != VERSION {
            return Err(StoreError::UnsupportedVersion(version));
        }
        if version < 4 {
            tx.execute_batch(include_str!("../migrations/004_history_journal.sql"))?;
        }
        if version < 5 {
            tx.execute_batch(include_str!("../migrations/005_review_schedule.sql"))?;
        }
        if version < 6 {
            tx.execute_batch(include_str!("../migrations/006_incremental_tracker.sql"))?;
        }
        tx.commit()?;
        Ok(Self { conn })
    }

    /// Incremental material tracker. Stores fingerprints and metadata only.
    pub fn incremental_tracker(&mut self) -> incremental::Tracker<'_> {
        incremental::Tracker::new(&mut self.conn)
    }

    /// Local review task scheduler. Never executes searches itself.
    pub fn scheduler(&mut self) -> scheduler::Scheduler<'_> {
        scheduler::Scheduler::new(&mut self.conn)
    }

    /// Borrow the same local database for synthetic historical batches.
    pub fn history_journal(&mut self) -> crate::history::journal::Journal<'_> {
        crate::history::journal::Journal::new(&mut self.conn)
    }

    pub fn create(&mut self, id: &str, title: &str) -> Result<VersionedCase, StoreError> {
        let case = Case::new(id, title)?;
        let payload = encode(&case)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if load(&tx, id)?.is_some() { return Err(StoreError::DuplicateCase); }
        tx.execute("INSERT INTO case_state(id,revision,payload) VALUES(?1,1,?2)",
                   params![id, payload])?;
        tx.execute("INSERT INTO case_identity(case_id,generation) VALUES(?1,lower(hex(randomblob(16))))", [id])?;
        append_audit(&tx, id, 1, "create")?;
        tx.commit()?;
        Ok(VersionedCase { revision: 1, case })
    }

    pub fn get(&self, id: &str) -> Result<VersionedCase, StoreError> {
        let v = load(&self.conn, id)?.ok_or(StoreError::MissingCase)?;
        check_current(&v.case, legal_guard::unix_now()?)?;
        Ok(v)
    }

    pub fn list_ids(&self) -> Result<Vec<String>, StoreError> {
        let mut s = self.conn.prepare("SELECT id FROM case_state ORDER BY id")?;
        let rows = s.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<Result<Vec<String>, _>>()?)
    }

    pub fn audit(&self, id: &str) -> Result<Vec<AuditEntry>, StoreError> {
        let mut s = self.conn.prepare(
            "SELECT revision,action,recorded_at FROM audit_event WHERE case_id=?1 ORDER BY revision")?;
        let rows = s.query_map([id], |r| Ok(AuditEntry {
            revision: r.get(0)?, action: r.get(1)?, recorded_at: r.get(2)?,
        }))?;
        Ok(rows.collect::<Result<Vec<AuditEntry>, _>>()?)
    }

    /// One SQLite read transaction binds context, identity and audit metadata
    /// to the same snapshot. No old evidence bodies are retained.
    pub(crate) fn context_read(&self, id: &str, request: crate::context::Request)
        -> Result<crate::context::Response, crate::context::ContextError> {
        use crate::context::{self, ContextError, Cursor};
        let tx = self.conn.unchecked_transaction().map_err(StoreError::from)?;
        let v = load(&tx, id)?.ok_or(StoreError::MissingCase)?;
        check_current(&v.case, legal_guard::unix_now().map_err(StoreError::from)?)?;
        let generation: String = tx.query_row("SELECT generation FROM case_identity WHERE case_id=?1",
            [id], |r| r.get(0)).map_err(StoreError::from)?;
        if generation.len() != 32 || !generation.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(ContextError::Store(StoreError::InvalidSnapshot));
        }
        let cursor = Cursor { generation, revision: v.revision };
        let response = context::build(&tx, &v.case, cursor, request)?;
        tx.commit().map_err(StoreError::from)?;
        Ok(response)
    }

    /// Candidate promotion is a single transaction: identity, state, provenance
    /// and audit either commit together or roll back together.
    pub(crate) fn promote_candidate(&mut self, case_id: &str, expected: &crate::context::Cursor,
        candidate: &crate::content::Candidate, issue_id: &str, scope: &str)
        -> Result<crate::identity::Promotion, crate::identity::IdentityError> {
        use crate::identity::{IdentityError, Promotion};
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(StoreError::from)?;
        let mut v = load(&tx, case_id)?.ok_or(StoreError::MissingCase)?;
        let generation: String = tx.query_row("SELECT generation FROM case_identity WHERE case_id=?1",
            [case_id], |r| r.get(0)).map_err(StoreError::from)?;
        if generation != expected.generation || v.revision != expected.revision {
            return Err(IdentityError::StaleCursor);
        }
        check_current(&v.case, legal_guard::unix_now().map_err(StoreError::from)?)?;
        let anchor = candidate.anchor();
        let conflict: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM candidate_anchor
            WHERE case_id=?1 AND source_ref=?2 AND digest<>?3)",
            params![case_id, anchor.reference(), anchor.digest()], |r| r.get(0)).map_err(StoreError::from)?;
        if conflict { return Err(IdentityError::ReferenceConflict); }
        let kind = candidate.kind().key();
        let existing: Option<String> = tx.query_row("SELECT issue_id FROM candidate_issue
            WHERE case_id=?1 AND kind=?2 AND scope_key=?3",
            params![case_id,kind,scope], |r|r.get(0)).optional().map_err(StoreError::from)?;
        let (actual, created) = match existing {
            Some(id) => {
                if !v.case.issues.contains_key(&id) { return Err(IdentityError::Store(StoreError::InvalidSnapshot)); }
                (id,false)
            }
            None => {
                let cmd = candidate.propose(issue_id,true).map_err(IdentityError::Content)?;
                if let Command::AddIssue(i) = cmd { v.case.add_issue(i).map_err(StoreError::from)?; }
                else { return Err(IdentityError::Store(StoreError::InvalidSnapshot)); }
                tx.execute("INSERT INTO candidate_issue(case_id,kind,scope_key,issue_id)
                    VALUES(?1,?2,?3,?4)",params![case_id,kind,scope,issue_id]).map_err(StoreError::from)?;
                (issue_id.to_string(),true)
            }
        };
        let count:i64=tx.query_row("SELECT count(*) FROM candidate_anchor WHERE case_id=?1 AND issue_id=?2",
            params![case_id,actual],|r|r.get(0)).map_err(StoreError::from)?;
        let already:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM candidate_anchor WHERE case_id=?1 AND issue_id=?2 AND source_ref=?3)",
            params![case_id,actual,anchor.reference()],|r|r.get(0)).map_err(StoreError::from)?;
        if !already && count>=crate::identity::max_origins() as i64{return Err(IdentityError::OriginLimit);}
        let attached = tx.execute("INSERT INTO candidate_anchor(case_id,issue_id,source_ref,digest)
            VALUES(?1,?2,?3,?4) ON CONFLICT(case_id,issue_id,source_ref) DO NOTHING",
            params![case_id,actual,anchor.reference(),anchor.digest()]).map_err(StoreError::from)? == 1;
        let revision = if created || attached {
            let next = v.revision.checked_add(1).ok_or(StoreError::RevisionOverflow)?;
            let payload = encode(&v.case)?;
            let n = tx.execute("UPDATE case_state SET revision=?1,payload=?2 WHERE id=?3 AND revision=?4",
                params![next,payload,case_id,v.revision]).map_err(StoreError::from)?;
            if n!=1 { return Err(IdentityError::Store(StoreError::InvalidSnapshot)); }
            append_audit(&tx,case_id,next,if created {"add_issue"} else {"link"})?;
            next
        } else { v.revision };
        tx.commit().map_err(StoreError::from)?;
        Ok(Promotion{issue_id:actual,revision,created,anchor_added:attached})
    }

    /// Read current synthetic provenance only; no document bodies or source judgments.
    pub fn candidate_origins(&self,case_id:&str,expected:&crate::context::Cursor,issue_id:&str)
        -> Result<Vec<crate::identity::Origin>,crate::identity::IdentityError> {
        use crate::identity::{IdentityError,Origin};
        let tx=self.conn.unchecked_transaction().map_err(StoreError::from)?;
        let v=load(&tx,case_id)?.ok_or(StoreError::MissingCase)?;
        check_current(&v.case,legal_guard::unix_now().map_err(StoreError::from)?)?;
        let generation:String=tx.query_row("SELECT generation FROM case_identity WHERE case_id=?1",
            [case_id],|r|r.get(0)).map_err(StoreError::from)?;
        if generation!=expected.generation || v.revision!=expected.revision {return Err(IdentityError::StaleCursor);}
        if !v.case.issues.contains_key(issue_id){return Err(IdentityError::Store(StoreError::Core(Error::UnknownIssue)));}
        let out={
            let mut stmt=tx.prepare("SELECT source_ref,digest FROM candidate_anchor WHERE case_id=?1 AND issue_id=?2
                ORDER BY source_ref").map_err(StoreError::from)?;
            let rows=stmt.query_map(params![case_id,issue_id],|r|Ok(Origin{reference:r.get(0)?,digest:r.get(1)?}))
                .map_err(StoreError::from)?;
            rows.collect::<Result<Vec<_>,_>>().map_err(StoreError::from)?
        };
        tx.commit().map_err(StoreError::from)?;
        Ok(out)
    }

    /// Read one issue graph from a consistent, retention-checked snapshot.
    pub fn evidence_graph(&self,id:&str,issue:&str,expected:&crate::context::Cursor)
        -> Result<crate::graph::Packet,crate::graph::GraphError>{
        use crate::graph::{self,GraphError};
        let tx=self.conn.unchecked_transaction().map_err(StoreError::from)?;
        let v=load(&tx,id)?.ok_or(StoreError::MissingCase)?;
        check_current(&v.case,legal_guard::unix_now().map_err(StoreError::from)?)?;
        let generation:String=tx.query_row("SELECT generation FROM case_identity WHERE case_id=?1",
            [id],|r|r.get(0)).map_err(StoreError::from)?;
        if generation!=expected.generation || v.revision!=expected.revision{return Err(GraphError::StaleCursor);}
        let packet=graph::build(&v.case,issue,expected.clone())?;
        tx.commit().map_err(StoreError::from)?;
        Ok(packet)
    }

    /// A failed command, stale revision or failed audit insert rolls back everything.
    pub fn apply(&mut self, id: &str, expected: i64, command: Command)
        -> Result<VersionedCase, StoreError> {
        self.apply_inner(id, expected, None, command)
    }

    /// New review/UI entry points must bind both generation and revision.
    pub fn apply_checked(&mut self, id: &str, expected: &crate::context::Cursor, command: Command)
        -> Result<VersionedCase, StoreError> {
        self.apply_inner(id, expected.revision, Some(&expected.generation), command)
    }

    fn apply_inner(&mut self, id:&str, expected:i64, generation:Option<&str>, command:Command)
        -> Result<VersionedCase,StoreError> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut current = load(&tx, id)?.ok_or(StoreError::MissingCase)?;
        if let Some(expected_generation)=generation {
            let actual:String=tx.query_row("SELECT generation FROM case_identity WHERE case_id=?1",
                [id],|r|r.get(0))?;
            if actual!=expected_generation{return Err(StoreError::StaleGeneration);}
        }
        check_revision(expected, current.revision)?;
        let now = legal_guard::unix_now()?;
        if !matches!(&command, Command::PurgeExpired | Command::EraseEvidence { .. }) {
            check_current(&current.case, now)?;
        }
        let action = command.action();
        command.apply(&mut current.case, now)?;
        // A partial erasure of a blocked case must not return remaining expired data.
        check_current(&current.case, now)?;
        let next = current.revision.checked_add(1).ok_or(StoreError::RevisionOverflow)?;
        let payload = encode(&current.case)?;
        let n = tx.execute("UPDATE case_state SET revision=?1,payload=?2 WHERE id=?3 AND revision=?4",
            params![next, payload, id, expected])?;
        if n != 1 { return Err(StoreError::InvalidSnapshot); }
        append_audit(&tx, id, next, action)?;
        tx.commit()?;
        current.revision = next;
        Ok(current)
    }

    /// Erase the current case and its case-specific audit rows.
    /// Does not certify erasure from backups, other files, or storage hardware.
    pub fn delete_case(&mut self, id: &str, expected: i64) -> Result<(), StoreError> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current = load(&tx, id)?.ok_or(StoreError::MissingCase)?;
        check_revision(expected, current.revision)?;
        let n = tx.execute("DELETE FROM case_state WHERE id=?1 AND revision=?2", params![id, expected])?;
        if n != 1 { return Err(StoreError::InvalidSnapshot); }
        tx.commit()?;
        Ok(())
    }
}

fn check_revision(expected: i64, actual: i64) -> Result<(), StoreError> {
    if expected != actual { return Err(StoreError::StaleRevision { expected, actual }); }
    Ok(())
}

fn append_audit(tx: &Transaction<'_>, id: &str, revision: i64, action: &str)
    -> Result<(), StoreError> {
    tx.execute("INSERT INTO audit_event(case_id,revision,action) VALUES(?1,?2,?3)",
        params![id, revision, action])?;
    Ok(())
}

fn load(conn: &Connection, id: &str) -> Result<Option<VersionedCase>, StoreError> {
    let row: Option<(i64, String)> = conn.query_row(
        "SELECT revision,payload FROM case_state WHERE id=?1", [id],
        |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    match row {
        None => Ok(None),
        Some((revision, payload)) => {
            let case = decode(&payload)?;
            if case.id != id || revision < 1 { return Err(StoreError::InvalidSnapshot); }
            Ok(Some(VersionedCase { revision, case }))
        }
    }
}

// Private persistence DTOs. The public domain objects cannot be directly
// deserialized by consumers to bypass their constructors or transitions.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u32,
    id: String,
    title: String,
    lifecycle: Lifecycle,
    issues: Vec<IssueRow>,
    evidence: Vec<EvidenceRow>,
    reviews: Vec<ReviewRow>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct IssueRow {
    id: String, question: String, criterion: String, axis: Axis, weight: u32,
    min_origins: usize, state: State, linked: BTreeSet<String>,
    accepted_basis: BTreeSet<String>, decision_note: Option<String>,
    #[serde(default)] rdvp: Option<RdvpRecord>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EvidenceRow {
    id: String, source_ref: String, origin_group: String,
    direction: Direction, status: EvidenceStatus,
    #[serde(default)] admission: Option<AdmissionRecord>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewRow { issue_id: String, date: String, scope: String, outcome: SearchOutcome }

fn encode(c: &Case) -> Result<String, StoreError> {
    validate(c)?;
    let snapshot = Snapshot {
        version: SNAPSHOT_VERSION, id: c.id.clone(), title: c.title.clone(),
        lifecycle: c.lifecycle,
        issues: c.issues.values().map(|i| IssueRow {
            id: i.id.clone(), question: i.question.clone(), criterion: i.criterion.clone(),
            axis: i.axis, weight: i.weight, min_origins: i.min_origins, state: i.state,
            linked: i.linked.clone(), accepted_basis: i.accepted_basis.clone(),
            decision_note: i.decision_note.clone(), rdvp: i.rdvp.clone(),
        }).collect(),
        evidence: c.evidence.values().map(|e| EvidenceRow {
            id: e.id.clone(), source_ref: e.source_ref.clone(), origin_group: e.origin_group.clone(),
            direction: e.direction, status: e.status, admission: e.admission.clone(),
        }).collect(),
        reviews: c.reviews.iter().map(|r| ReviewRow {
            issue_id: r.issue_id.clone(), date: r.date.clone(), scope: r.scope.clone(), outcome: r.outcome,
        }).collect(),
    };
    Ok(serde_json::to_string(&snapshot)?)
}

fn decode(payload: &str) -> Result<Case, StoreError> {
    let snapshot: Snapshot = serde_json::from_str(payload)?;
    if snapshot.version != 1 && snapshot.version != SNAPSHOT_VERSION { return Err(StoreError::InvalidSnapshot); }
    let legacy = snapshot.version == 1;
    let mut c = Case::new(&snapshot.id, &snapshot.title)?;
    for e in snapshot.evidence {
        let mut item = Evidence::new(&e.id, &e.source_ref, &e.origin_group, e.direction)?;
        item.status = e.status;
        if !legacy && e.admission.is_none() { return Err(StoreError::InvalidSnapshot); }
        item.admission = if legacy { None } else { e.admission };
        if c.evidence.insert(item.id.clone(), item).is_some() {
            return Err(StoreError::InvalidSnapshot);
        }
    }
    for i in snapshot.issues {
        let mut item = Issue::new(&i.id, &i.question, &i.criterion, i.axis, i.weight, i.min_origins)?;
        item.state = i.state;
        item.linked = i.linked;
        item.accepted_basis = i.accepted_basis;
        item.decision_note = i.decision_note;
        if !legacy && item.state == State::Verified && i.rdvp.is_none() { return Err(StoreError::InvalidSnapshot); }
        item.rdvp = if legacy { None } else { i.rdvp };
        if c.issues.insert(item.id.clone(), item).is_some() {
            return Err(StoreError::InvalidSnapshot);
        }
    }
    for r in snapshot.reviews {
        c.record_review(Review { issue_id: r.issue_id, date: r.date, scope: r.scope, outcome: r.outcome })?;
    }
    c.lifecycle = snapshot.lifecycle;
    validate(&c)?;
    Ok(c)
}

fn validate(c: &Case) -> Result<(), StoreError> {
    for e in c.evidence.values() {
        if let Some(a) = &e.admission {
            if !a.valid_for(&e.source_ref) { return Err(StoreError::InvalidSnapshot); }
        }
    }
    for i in c.issues.values() {
        if i.linked.iter().any(|id| !c.evidence.contains_key(id)) {
            return Err(StoreError::InvalidSnapshot);
        }
        if i.state != State::Verified {
            if !i.accepted_basis.is_empty() || i.rdvp.is_some() { return Err(StoreError::InvalidSnapshot); }
            continue;
        }
        if i.rdvp.as_ref().is_some_and(|r| !r.valid()) { return Err(StoreError::InvalidSnapshot); }
        if i.decision_note.as_ref().map_or(true, |s| s.trim().is_empty()) {
            return Err(StoreError::InvalidSnapshot);
        }
        for id in &i.accepted_basis {
            if !i.linked.contains(id) { return Err(StoreError::InvalidSnapshot); }
            let e = c.evidence.get(id).ok_or(StoreError::InvalidSnapshot)?;
            if e.status != EvidenceStatus::Accepted || e.direction != Direction::Supports {
                return Err(StoreError::InvalidSnapshot);
            }
        }
        if crate::graph::group_count(i.accepted_basis.iter().map(|k| &c.evidence[k])) < i.min_origins || i.linked.iter().any(|id| {
            let e = &c.evidence[id];
            e.status == EvidenceStatus::Accepted && e.direction == Direction::Refutes
        }) { return Err(StoreError::InvalidSnapshot); }
    }
    if c.lifecycle == Lifecycle::Resolved &&
        (!c.issues.values().any(|i| i.state == State::Verified) ||
         c.issues.values().any(|i| !matches!(i.state, State::Verified | State::NotApplicable))) {
        return Err(StoreError::InvalidSnapshot);
    }
    Ok(())
}

fn is_current(e: &Evidence, now: u64) -> bool {
    e.admission.as_ref().is_some_and(|a| a.valid_for(&e.source_ref) && a.current(now))
}
fn check_current(c: &Case, now: u64) -> Result<(), StoreError> {
    if c.evidence.values().any(|e| !is_current(e, now)) ||
        c.issues.values().any(|i| i.state == State::Verified &&
            !i.rdvp.as_ref().is_some_and(|r| r.valid() && r.reviewed_at() <= now)) {
        return Err(StoreError::RetentionReviewRequired);
    }
    Ok(())
}
