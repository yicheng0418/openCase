//! Read-only, bounded AI context protocol. No LLM, network or MCP transport.
use crate::{storage::{Store, StoreError}, Axis, Case, Direction, EvidenceStatus, Lifecycle, State};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u32 = 1;
pub const MAX_PAGE: usize = 50;
pub const MAX_RESPONSE_BYTES: usize = 65_536;
const MAX_TEXT_BYTES: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cursor { pub generation: String, pub revision: i64 }

#[derive(Debug)]
pub enum ContextError { Store(StoreError), InvalidPage, StaleCursor, UnknownIssue, ResponseTooLarge }
impl From<StoreError> for ContextError {
    fn from(e: StoreError) -> Self { Self::Store(e) }
}
#[derive(Debug, Clone)]
pub enum Request {
    Digest,
    Changes { since: Cursor, limit: usize },
    OpenIssues { cursor: Cursor, offset: usize, limit: usize },
    EvidenceRefs { cursor: Cursor, issue: String, offset: usize, limit: usize },
}
#[derive(Debug, Serialize)]
pub struct AxisDigest {
    pub verified_weight: u64,
    pub applicable_weight: u64,
    pub unknown_count: usize,
    pub not_applicable_count: usize,
}
#[derive(Debug, Serialize)]
pub struct Digest {
    pub protocol_version: u32,
    pub cursor: Cursor,
    pub lifecycle: Lifecycle,
    pub fact: AxisDigest,
    pub disposition: AxisDigest,
    pub open_count: usize,
    pub total_issues: usize,
    pub evidence_count: usize,
}
#[derive(Debug, Serialize)]
pub struct IssueView {
    pub id: String,
    pub axis: Axis,
    pub state: State,
    pub question: String,
    pub criterion: String,
    pub text_truncated: bool,
    pub linked_evidence: usize,
}
#[derive(Debug, Serialize)]
pub struct EvidenceView {
    pub id: String,
    pub reference: String,
    pub declared_origin: String,
    pub direction: Direction,
    pub status: EvidenceStatus,
    pub used_in_verification: bool,
}
#[derive(Debug, Serialize)]
pub struct Change {
    pub revision: i64,
    pub action: String,
    pub recorded_at: String,
}
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Response {
    Digest { digest: Digest },
    Unchanged { cursor: Cursor },
    ResetRequired { digest: Digest },
    Changes { digest: Digest, changes: Vec<Change>, next_revision: Option<i64> },
    OpenIssues { cursor: Cursor, items: Vec<IssueView>, next_offset: Option<usize> },
    EvidenceRefs { cursor: Cursor, items: Vec<EvidenceView>, next_offset: Option<usize> },
}

pub fn query(store: &Store, id: &str, request: Request) -> Result<Response, ContextError> {
    let response = store.context_read(id, request)?;
    // Fail closed if an oversized field or page would exceed the wire budget.
    // Callers can retry smaller pages. Never silently omit evidence metadata.
    let bytes = serde_json::to_vec(&response).map_err(StoreError::from)?;
    if bytes.len() > MAX_RESPONSE_BYTES { return Err(ContextError::ResponseTooLarge); }
    Ok(response)
}

fn digest(c: &Case, cursor: Cursor) -> Digest {
    let axis = |a| {
        let p = c.progress(a);
        AxisDigest { verified_weight: p.verified_weight, applicable_weight: p.applicable_weight,
            unknown_count: p.unknown_count, not_applicable_count: p.not_applicable_count }
    };
    Digest { protocol_version: PROTOCOL_VERSION, cursor, lifecycle: c.lifecycle,
        fact: axis(Axis::Fact), disposition: axis(Axis::Disposition),
        open_count: c.issues.values().filter(|i| open(i.state)).count(),
        total_issues: c.issues.len(), evidence_count: c.evidence.len() }
}
fn open(s: State) -> bool { !matches!(s, State::Verified | State::NotApplicable) }
fn page(limit: usize) -> Result<(), ContextError> {
    if limit == 0 || limit > MAX_PAGE { Err(ContextError::InvalidPage) } else { Ok(()) }
}
fn text(s: &str) -> (String, bool) {
    if s.len() <= MAX_TEXT_BYTES { return (s.into(), false); }
    let mut n = MAX_TEXT_BYTES;
    while !s.is_char_boundary(n) { n -= 1; }
    (s[..n].into(), true)
}
fn next(offset: usize, count: usize, total: usize) -> Option<usize> {
    offset.checked_add(count).filter(|n| *n < total)
}

pub(crate) fn build(conn: &Connection, c: &Case, cursor: Cursor, request: Request)
    -> Result<Response, ContextError> {
    match request {
        Request::Digest => Ok(Response::Digest { digest: digest(c, cursor) }),
        Request::Changes { since, limit } => {
            page(limit)?;
            if since.generation != cursor.generation || since.revision < 1 || since.revision > cursor.revision {
                return Ok(Response::ResetRequired { digest: digest(c, cursor) });
            }
            if since.revision == cursor.revision { return Ok(Response::Unchanged { cursor }); }
            let mut stmt = conn.prepare("SELECT revision,action,recorded_at FROM audit_event
                WHERE case_id=?1 AND revision>?2 AND revision<=?3 ORDER BY revision LIMIT ?4")
                .map_err(StoreError::from)?;
            let rows = stmt.query_map(params![c.id, since.revision, cursor.revision, limit as i64],
                |r| Ok(Change { revision: r.get(0)?, action: r.get(1)?, recorded_at: r.get(2)? }))
                .map_err(StoreError::from)?;
            let changes = rows.collect::<Result<Vec<_>,_>>().map_err(StoreError::from)?;
            // Audit is metadata, not a historical content diff. Missing revisions
            // require a fresh digest, not an invented complete change history.
            if changes.is_empty() || changes.iter().enumerate().any(|(n,x)|
                since.revision.checked_add(n as i64 + 1) != Some(x.revision)) {
                return Ok(Response::ResetRequired { digest: digest(c, cursor) });
            }
            let last = changes.last().unwrap().revision;
            let next_revision = (last < cursor.revision).then_some(last);
            Ok(Response::Changes { digest: digest(c, cursor), changes, next_revision })
        }
        Request::OpenIssues { cursor: expected, offset, limit } => {
            page(limit)?;
            if expected != cursor { return Err(ContextError::StaleCursor); }
            let total = c.issues.values().filter(|i| open(i.state)).count();
            if offset > total { return Err(ContextError::InvalidPage); }
            let items: Vec<_> = c.issues.values().filter(|i| open(i.state)).skip(offset).take(limit)
                .map(|i| {
                    let (question,q) = text(&i.question);
                    let (criterion,k) = text(&i.criterion);
                    IssueView { id: i.id.clone(), axis: i.axis, state: i.state,
                        question, criterion, text_truncated: q || k, linked_evidence: i.linked.len() }
                }).collect();
            let next_offset = next(offset, items.len(), total);
            Ok(Response::OpenIssues { cursor, items, next_offset })
        }
        Request::EvidenceRefs { cursor: expected, issue, offset, limit } => {
            page(limit)?;
            if expected != cursor { return Err(ContextError::StaleCursor); }
            let i = c.issues.get(&issue).ok_or(ContextError::UnknownIssue)?;
            // Withdrawn evidence is not transmitted to the AI context.
            let available = || i.linked.iter().filter_map(|id| c.evidence.get(id))
                .filter(|e| e.status != EvidenceStatus::Withdrawn);
            let total = available().count();
            if offset > total { return Err(ContextError::InvalidPage); }
            let items: Vec<_> = available().skip(offset).take(limit).map(|e| EvidenceView {
                id: e.id.clone(), reference: e.source_ref.clone(), declared_origin: e.origin_group.clone(),
                direction: e.direction, status: e.status, used_in_verification: i.accepted_basis.contains(&e.id)
            }).collect();
            let next_offset = next(offset, items.len(), total);
            Ok(Response::EvidenceRefs { cursor, items, next_offset })
        }
    }
}
