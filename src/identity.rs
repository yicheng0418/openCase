//! Phase 3A: conservative material identity, pairwise event suggestions and
//! explicitly reviewed candidate promotion. No automated event merges.
use crate::{content::{Anchor,Candidate,ContentError},context::Cursor,storage::{Store,StoreError}};
use serde::Serialize;
use std::collections::BTreeMap;

pub const MAX_STAGED:usize=256;
const MAX_ORIGINS:usize=256;

#[derive(Debug)]
pub enum IdentityError {
    InvalidHint, WorkspaceFull, ReferenceConflict, UnknownAnchor,
    ConfirmationRequired, StaleCursor, Content(ContentError), Store(StoreError), OriginLimit,
}
impl From<StoreError> for IdentityError {
    fn from(e:StoreError)->Self{Self::Store(e)}
}
fn token(s:&str)->bool{
    !s.is_empty()&&s.len()<=64&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_'))
}
/// Reviewer-declared incident metadata, not publication time or person identity.
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Hint {
    area:String, category:String, incident_day:Option<u32>, incident_key:Option<String>,
}
impl Hint {
    pub fn new(area:&str,category:&str,incident_day:Option<u32>,incident_key:Option<&str>)
        ->Result<Self,IdentityError>{
        if !token(area)||!token(category)||incident_key.is_some_and(|s|!token(s)){
            return Err(IdentityError::InvalidHint);
        }
        Ok(Self{area:area.into(),category:category.into(),incident_day,
            incident_key:incident_key.map(str::to_owned)})
    }
}
#[derive(Debug,Clone,Copy,PartialEq,Eq,Serialize)]
pub enum Relation {
    SameNormalizedMaterial,
    ConflictingDeclaredKey,
    SharedDeclaredKey,
    SimilarIncidentMetadata,
    Insufficient,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum StageResult { Added, AlreadyPresent }
struct Staged{anchor:Anchor,hint:Hint}
#[derive(Default)]
pub struct Workspace{items:BTreeMap<String,Staged>}
impl Workspace{
    pub fn new()->Self{Self::default()}
    pub fn stage(&mut self,anchor:Anchor,hint:Hint)->Result<StageResult,IdentityError>{
        if let Some(old)=self.items.get(anchor.reference()){
            if old.anchor==anchor&&old.hint==hint{return Ok(StageResult::AlreadyPresent);}
            return Err(IdentityError::ReferenceConflict);
        }
        if self.items.len()>=MAX_STAGED{return Err(IdentityError::WorkspaceFull);}
        self.items.insert(anchor.reference().into(),Staged{anchor,hint});
        Ok(StageResult::Added)
    }
    pub fn remove(&mut self,reference:&str)->bool{self.items.remove(reference).is_some()}
    /// Pairwise comparison only; no transitive merging and no truth/probability score.
    pub fn compare(&self,left:&str,right:&str)->Result<Relation,IdentityError>{
        let a=self.items.get(left).ok_or(IdentityError::UnknownAnchor)?;
        let b=self.items.get(right).ok_or(IdentityError::UnknownAnchor)?;
        let x=&a.hint;let y=&b.hint;
        if let (Some(k),Some(l))=(&x.incident_key,&y.incident_key){
            if k!=l || x.area!=y.area || x.category!=y.category{
                return Ok(Relation::ConflictingDeclaredKey);
            }
            if a.anchor.digest()==b.anchor.digest(){return Ok(Relation::SameNormalizedMaterial);}
            return Ok(Relation::SharedDeclaredKey);
        }
        if a.anchor.digest()==b.anchor.digest(){return Ok(Relation::SameNormalizedMaterial);}
        if x.area==y.area&&x.category==y.category&&x.incident_day.is_some()&&x.incident_day==y.incident_day{
            return Ok(Relation::SimilarIncidentMetadata);
        }
        Ok(Relation::Insufficient)
    }
    /// Human chooses the case and the specific obligation scope.
    /// Same kind plus same scope in the same case reuses the existing issue.
    /// Different scopes remain distinct even when the question template matches.
    pub fn promote(&self,store:&mut Store,case_id:&str,cursor:&Cursor,candidate:&Candidate,
        issue_id:&str,scope:&str,confirmed:bool)->Result<Promotion,IdentityError>{
        if !confirmed{return Err(IdentityError::ConfirmationRequired);}
        if !token(scope)||!token(issue_id){return Err(IdentityError::InvalidHint);}
        let staged=self.items.get(candidate.reference()).ok_or(IdentityError::UnknownAnchor)?;
        if &staged.anchor!=candidate.anchor(){return Err(IdentityError::ReferenceConflict);}
        store.promote_candidate(case_id,cursor,candidate,issue_id,scope)
    }
}
#[derive(Debug,Serialize)]
pub struct Promotion{
    pub issue_id:String,pub revision:i64,pub created:bool,pub anchor_added:bool,
}
#[derive(Debug,Serialize)]
pub struct Origin{pub reference:String,pub digest:String}
pub(crate) fn max_origins()->usize{MAX_ORIGINS}
