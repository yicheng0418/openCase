//! Phase 1C: conservative, local-only policy for synthetic fixtures.
//! Explicit reviewer declarations are not legal findings or automated privacy detection.
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

pub const POLICY_VERSION: u32 = 1;
pub const MAX_RETENTION_DAYS: u16 = 90;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceKind { Synthetic, PublicWeb, Restricted, Unknown }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Access { Confirmed, Denied, Unknown }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Purpose { FixtureTesting, PublicInterest, Other, Unknown }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DataClass { NonPersonal, Personal, Sensitive, Minor, Unknown }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Finding { Confirmed, Failed, Unknown }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdmissionRequest {
    pub source: SourceKind,
    pub access: Access,
    pub purpose: Purpose,
    pub data_class: DataClass,
    pub necessity: Finding,
    pub retention_days: u16,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyError {
    AccessNotConfirmed, UnsupportedSource, PurposeNotApproved,
    PersonalOrUnknownData, NecessityNotConfirmed, InvalidReference,
    InvalidRetention, IncompleteReview, Clock,
}

/// The stored record contains typed declarations, never a copied article.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AdmissionRecord {
    policy: u32,
    request: AdmissionRequest,
    admitted_at: u64,
    expires_at: u64,
}
fn check(source_ref: &str, request: &AdmissionRequest) -> Result<(), PolicyError> {
    if request.access != Access::Confirmed { return Err(PolicyError::AccessNotConfirmed); }
    // Network access and real-world data ingestion have NOT been enabled.
    if request.source != SourceKind::Synthetic { return Err(PolicyError::UnsupportedSource); }
    if request.purpose != Purpose::FixtureTesting { return Err(PolicyError::PurposeNotApproved); }
    if request.data_class != DataClass::NonPersonal { return Err(PolicyError::PersonalOrUnknownData); }
    if request.necessity != Finding::Confirmed { return Err(PolicyError::NecessityNotConfirmed); }
    let token = source_ref.strip_prefix("synthetic:").ok_or(PolicyError::InvalidReference)?;
    if token.is_empty() || token.len() > 96 ||
        !token.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.') {
        return Err(PolicyError::InvalidReference);
    }
    if !(1..=MAX_RETENTION_DAYS).contains(&request.retention_days) {
        return Err(PolicyError::InvalidRetention);
    }
    Ok(())
}

/// Preview only; storage independently rechecks on write.
pub fn preview(source_ref: &str, request: &AdmissionRequest) -> Result<(), PolicyError> {
    check(source_ref, request)
}
pub(crate) fn admit(source_ref: &str, request: &AdmissionRequest, now: u64) -> Result<AdmissionRecord, PolicyError> {
    check(source_ref, request)?;
    let expires_at = now.checked_add(u64::from(request.retention_days) * 86400).ok_or(PolicyError::Clock)?;
    Ok(AdmissionRecord { policy: POLICY_VERSION, request: request.clone(), admitted_at: now, expires_at })
}
impl AdmissionRecord {
    pub(crate) fn valid_for(&self, source_ref: &str) -> bool {
        self.policy == POLICY_VERSION && check(source_ref, &self.request).is_ok() &&
            self.admitted_at.checked_add(u64::from(self.request.retention_days) * 86400) == Some(self.expires_at)
    }
    pub(crate) fn current(&self, now: u64) -> bool { self.admitted_at <= now && now < self.expires_at }
}

/// Six Article 1026-inspired factors plus purpose and privacy checks.
/// A confirmed factor is a reviewer declaration, not a legal determination.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RdvpChecklist {
    pub source_credibility: Finding,
    pub disputed_content_investigated: Finding,
    pub timeliness_checked: Finding,
    pub public_order_considered: Finding,
    pub reputation_risk_considered: Finding,
    pub verification_capacity_considered: Finding,
    pub purpose_confirmed: Finding,
    pub privacy_minimized: Finding,
}
impl RdvpChecklist {
    pub fn ready(&self) -> bool {
        [self.source_credibility, self.disputed_content_investigated,
         self.timeliness_checked, self.public_order_considered,
         self.reputation_risk_considered, self.verification_capacity_considered,
         self.purpose_confirmed, self.privacy_minimized].iter().all(|f| *f == Finding::Confirmed)
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RdvpRecord { policy: u32, checklist: RdvpChecklist, reviewed_at: u64 }
impl RdvpRecord {
    pub(crate) fn valid(&self) -> bool { self.policy == POLICY_VERSION && self.checklist.ready() }
    pub(crate) fn reviewed_at(&self) -> u64 { self.reviewed_at }
}
pub(crate) fn review(checklist: RdvpChecklist, now: u64) -> Result<RdvpRecord, PolicyError> {
    if !checklist.ready() { return Err(PolicyError::IncompleteReview); }
    Ok(RdvpRecord { policy: POLICY_VERSION, checklist, reviewed_at: now })
}
pub(crate) fn unix_now() -> Result<u64, PolicyError> {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).map_err(|_| PolicyError::Clock)
}
