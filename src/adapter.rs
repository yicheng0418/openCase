//! Phase 2A: bounded offline retrieval of synthetic fixtures only.
//! No network, arbitrary plugin execution, automatic fact verification or raw article transfer.
use crate::{legal_guard::{self, Access, AdmissionRequest, PolicyError},
    storage::Command, Direction, Evidence, Error as CoreError};
use serde::Serialize;
use std::{collections::{BTreeMap, BTreeSet}, time::{Duration, Instant}};

pub const MAX_SOURCES: usize = 32;
pub const MAX_FIXTURES: usize = 1000;
pub const MAX_RESULTS: usize = 100;
pub const MAX_REQUESTS: u32 = 1000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdapterError {
    InvalidIdentifier, InvalidScope, InvalidLimits, DuplicateSource, DuplicateRecord,
    UnknownSource, TooManySources, TooManyFixtures, Policy(PolicyError), Core(CoreError),
}
impl From<PolicyError> for AdapterError {
    fn from(e: PolicyError) -> Self { Self::Policy(e) }
}
impl From<CoreError> for AdapterError {
    fn from(e: CoreError) -> Self { Self::Core(e) }
}
fn token(s: &str) -> bool {
    !s.is_empty() && s.len() <= 96 &&
        s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum SourceMode { SearchIndex, Feed, NoticeIndex, ChangeMonitor }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability { Ready, Denied, Unavailable, RateLimited }
#[derive(Debug, Clone)]
pub struct Fixture {
    id: String,
    reference: String,
    origin: String,
    timestamp: u64,
    tags: BTreeSet<String>,
}
impl Fixture {
    /// IDs, references and tags are synthetic tokens; no raw body or person fields.
    pub fn new(id: &str, reference: &str, origin: &str, timestamp: u64,
        tags: &[&str]) -> Result<Self, AdapterError> {
        if !token(id) || !token(origin) ||
            !reference.strip_prefix("synthetic:").is_some_and(token) ||
            tags.is_empty() || tags.len() > 16 || tags.iter().any(|s| !token(s)) {
            return Err(AdapterError::InvalidIdentifier);
        }
        Ok(Self { id: id.into(), reference: reference.into(), origin: origin.into(),
            timestamp, tags: tags.iter().map(|s| s.to_ascii_lowercase()).collect() })
    }
}
#[derive(Debug)]
pub struct OfflineSource {
    id: String,
    mode: SourceMode,
    access: Access,
    availability: Availability,
    cooldown: Duration,
    records: Vec<Fixture>,
}
impl OfflineSource {
    pub fn new(id: &str, mode: SourceMode, access: Access, availability: Availability,
        cooldown: Duration, records: Vec<Fixture>) -> Result<Self, AdapterError> {
        if !token(id) { return Err(AdapterError::InvalidIdentifier); }
        if records.len() > MAX_FIXTURES { return Err(AdapterError::TooManyFixtures); }
        let mut ids = BTreeSet::new();
        let mut refs = BTreeSet::new();
        if records.iter().any(|r| !ids.insert(&r.id) || !refs.insert(&r.reference)) {
            return Err(AdapterError::DuplicateRecord);
        }
        Ok(Self { id: id.into(), mode, access, availability, cooldown, records })
    }
}
#[derive(Debug, Clone)]
pub struct Scope {
    tags: BTreeSet<String>,
    from: u64,
    through: u64,
    limit: usize,
}
impl Scope {
    /// Inclusive time window, all tags must match. No unrestricted wildcard queries.
    pub fn new(tags: &[&str], from: u64, through: u64, limit: usize) -> Result<Self, AdapterError> {
        if from > through || tags.is_empty() || tags.len() > 16 || tags.iter().any(|s| !token(s)) {
            return Err(AdapterError::InvalidScope);
        }
        if limit == 0 || limit > MAX_RESULTS { return Err(AdapterError::InvalidLimits); }
        Ok(Self { tags: tags.iter().map(|s| s.to_ascii_lowercase()).collect(), from, through, limit })
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
pub enum RetrievalStatus {
    Found, EmptyWithinScope, Truncated, AccessDenied, AccessUnknown,
    Unavailable, RateLimited, Cooldown, BudgetExhausted,
}
#[derive(Debug, Clone, Serialize)]
pub struct Candidate {
    source_id: String,
    id: String,
    reference: String,
    origin: String,
    timestamp: u64,
}
impl Candidate {
    pub fn reference(&self) -> &str { &self.reference }
    pub fn origin(&self) -> &str { &self.origin }
    pub fn timestamp(&self) -> u64 { self.timestamp }
    pub fn source_id(&self) -> &str { &self.source_id }
    /// Caller supplies a proposed direction and admission request; neither is a fact finding.
    /// Storage rechecks policy independently; evidence remains pending.
    pub fn propose(&self, evidence_id: &str, direction: Direction,
        request: AdmissionRequest) -> Result<Command, AdapterError> {
        legal_guard::preview(&self.reference, &request)?;
        if !token(evidence_id) { return Err(AdapterError::InvalidIdentifier); }
        let evidence = Evidence::new(evidence_id, &self.reference, &self.origin, direction)?;
        Ok(Command::AddEvidence { evidence, request })
    }
}
#[derive(Debug, Clone, Serialize)]
pub struct Coverage {
    pub source_id: String,
    pub mode: SourceMode,
    pub status: RetrievalStatus,
    pub scanned: usize,
    pub returned: usize,
    pub matched: Option<usize>,
}
#[derive(Debug, Clone, Serialize)]
pub struct SearchPacket {
    pub protocol_version: u32,
    pub from: u64,
    pub through: u64,
    pub tags: Vec<String>,
    pub per_source_limit: usize,
    pub coverage: Vec<Coverage>,
    pub candidates: Vec<Candidate>,
    pub remaining_requests: u32,
    /// Declared groups among returned candidates only, not verified independence.
    pub declared_origin_groups: usize,
}
impl SearchPacket {
    /// True only for an empty result from every explicitly requested offline source,
    /// with no failures or truncation. Never a finding about reality or the full web.
    pub fn empty_within_scope(&self) -> bool {
        !self.coverage.is_empty() && self.coverage.iter().all(|c| c.status == RetrievalStatus::EmptyWithinScope)
    }
}

pub struct Session {
    sources: BTreeMap<String, OfflineSource>,
    last_attempt: BTreeMap<String, Instant>,
    remaining: u32,
}
impl Session {
    pub fn new(request_budget: u32) -> Result<Self, AdapterError> {
        if request_budget == 0 || request_budget > MAX_REQUESTS { return Err(AdapterError::InvalidLimits); }
        Ok(Self { sources: BTreeMap::new(), last_attempt: BTreeMap::new(), remaining: request_budget })
    }
    pub fn register(&mut self, source: OfflineSource) -> Result<(), AdapterError> {
        if self.sources.contains_key(&source.id) { return Err(AdapterError::DuplicateSource); }
        if self.sources.len() >= MAX_SOURCES { return Err(AdapterError::TooManySources); }
        self.sources.insert(source.id.clone(), source);
        Ok(())
    }
    /// Explicit source selection. All identifiers validated before consuming budget.
    pub fn search(&mut self, selected: &[&str], scope: &Scope) -> Result<SearchPacket, AdapterError> {
        let ids: BTreeSet<&str> = selected.iter().copied().collect();
        if ids.is_empty() || ids.len() != selected.len() || ids.len() > MAX_SOURCES {
            return Err(AdapterError::InvalidScope);
        }
        if ids.iter().any(|id| !self.sources.contains_key(*id)) { return Err(AdapterError::UnknownSource); }
        let mut coverage = Vec::new();
        let mut candidates = Vec::new();
        for id in ids {
            let s = &self.sources[id];
            let mut c = Coverage { source_id: id.into(), mode: s.mode,
                status: RetrievalStatus::Unavailable, scanned: 0, returned: 0, matched: None };
            let now = Instant::now();
            c.status = if s.access == Access::Denied || s.availability == Availability::Denied {
                RetrievalStatus::AccessDenied
            } else if s.access != Access::Confirmed {
                RetrievalStatus::AccessUnknown
            } else if self.remaining == 0 {
                RetrievalStatus::BudgetExhausted
            } else if self.last_attempt.get(id).is_some_and(|t| now.duration_since(*t) < s.cooldown) {
                RetrievalStatus::Cooldown
            } else {
                self.remaining -= 1;
                self.last_attempt.insert(id.into(), now);
                match s.availability {
                    Availability::Denied => RetrievalStatus::AccessDenied,
                    Availability::Unavailable => RetrievalStatus::Unavailable,
                    Availability::RateLimited => RetrievalStatus::RateLimited,
                    Availability::Ready => {
                        c.scanned = s.records.len();
                        let mut matches: Vec<&Fixture> = s.records.iter().filter(|r|
                            r.timestamp >= scope.from && r.timestamp <= scope.through &&
                            scope.tags.is_subset(&r.tags)).collect();
                        matches.sort_by(|a,b| b.timestamp.cmp(&a.timestamp).then_with(|| a.id.cmp(&b.id)));
                        c.matched = Some(matches.len());
                        for r in matches.iter().take(scope.limit) {
                            candidates.push(Candidate { source_id: id.into(), id: r.id.clone(),
                                reference: r.reference.clone(), origin: r.origin.clone(), timestamp: r.timestamp });
                            c.returned += 1;
                        }
                        if matches.is_empty() { RetrievalStatus::EmptyWithinScope }
                        else if matches.len() > scope.limit { RetrievalStatus::Truncated }
                        else { RetrievalStatus::Found }
                    }
                }
            };
            coverage.push(c);
        }
        let groups = candidates.iter().map(|c| &c.origin).collect::<BTreeSet<_>>().len();
        Ok(SearchPacket { protocol_version: 1, from: scope.from, through: scope.through,
            tags: scope.tags.iter().cloned().collect(), per_source_limit: scope.limit,
            coverage, candidates, remaining_requests: self.remaining, declared_origin_groups: groups })
    }
}
