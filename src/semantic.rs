//! Phase 3B: constrained semantic proposals from explicitly selected synthetic
//! material. No network, real model provider, auto-merge, or verification rights.
use crate::content::{Anchor,Batch,Candidate,IssueKind};
use serde::{Deserialize,Serialize};
use std::collections::BTreeSet;

pub const VERSION:u32=1;
pub const MAX_DOCS:usize=8;
pub const MAX_REQUEST_BYTES:usize=32*1024;
pub const MAX_REPLY_BYTES:usize=32*1024;
pub const MAX_PROPOSALS:usize=32;
pub const MAX_QUOTE_BYTES:usize=512;

#[derive(Debug,Clone,PartialEq,Eq)]
pub enum SemanticError {
    ConsentRequired, InvalidSelection, RequestTooLarge, ReplyTooLarge, InvalidJson,
    VersionMismatch, TooManyProposals, UnknownReference, DigestMismatch, InvalidSpan,
    QuoteMismatch, DuplicateProposal, InvalidPair, ProviderFailure, NotPromotable,
    ConfirmationRequired,
}
/// Human declaration for synthetic fixtures; this is not automatic privacy detection.
#[derive(Debug,Clone,Copy)]
pub struct Consent { pub synthetic_only:bool, pub local_processing:bool, pub approved:bool }

#[derive(Serialize)]
pub struct InputDocument { reference:String,digest:String,title:String,statement:String }
impl InputDocument {
    pub fn reference(&self)->&str{&self.reference}
    pub fn digest(&self)->&str{&self.digest}
    pub fn statement(&self)->&str{&self.statement}
}
#[derive(Serialize)]
pub struct Input {
    version:u32,
    documents:Vec<InputDocument>,
}
impl Input {
    pub fn documents(&self)->&[InputDocument]{&self.documents}
}
/// Implementations are trusted local code; no sandbox is implied by this trait.
/// A malicious implementation could copy the input, so only audited adapters may be used.
pub trait SemanticProvider {
    fn propose(&self,input:&Input)->Result<Vec<u8>,SemanticError>;
}
#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord,Deserialize,Serialize)]
pub enum Posture { ExplicitCommitment, Conditional, Historical, CompletionClaim, Negated, Uncertain }
#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord,Deserialize,Serialize)]
pub enum RelationKind { PossibleSameEvent, PossibleDifferentEvent, PossibleContradiction }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Span {
    reference:String,digest:String,start:usize,end:usize,quote:String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IssueProposal { kind:IssueKind, posture:Posture, span:Span }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RelationProposal { kind:RelationKind,left:Span,right:Span }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    version:u32,issues:Vec<IssueProposal>,relations:Vec<RelationProposal>,
}
/// Checked location in normalized statement, UTF-8 byte offsets; not a fact finding.
/// Raw quote is deliberately not retained or serialized.
#[derive(Debug,Clone,PartialEq,Eq,PartialOrd,Ord,Serialize)]
pub struct Citation { anchor:Anchor,start:usize,end:usize }
impl Citation {
    pub fn anchor(&self)->&Anchor{&self.anchor}
    pub fn range(&self)->(usize,usize){(self.start,self.end)}
}
#[derive(Debug,Serialize)]
pub struct Suggestion { kind:IssueKind,posture:Posture,citation:Citation }
impl Suggestion {
    pub fn kind(&self)->IssueKind{self.kind}
    pub fn posture(&self)->Posture{self.posture}
    pub fn citation(&self)->&Citation{&self.citation}
    /// Only a declared explicit commitment can enter the existing candidate
    /// workflow, and only after review of context. Even then no fact is verified.
    pub fn into_candidate(self,reviewed:bool)->Result<Candidate,SemanticError>{
        if !reviewed{return Err(SemanticError::ConfirmationRequired);}
        if self.posture!=Posture::ExplicitCommitment{return Err(SemanticError::NotPromotable);}
        Ok(Candidate::semantic(self.kind,self.citation.anchor))
    }
}
#[derive(Debug,Serialize)]
pub struct RelationSuggestion { pub kind:RelationKind,pub left:Citation,pub right:Citation }
#[derive(Debug,Serialize)]
pub struct Packet { pub version:u32,pub issues:Vec<Suggestion>,pub relations:Vec<RelationSuggestion> }

/// Explicit material selection, no implicit full-batch context or external transmission.
pub fn analyze<P:SemanticProvider>(provider:&P,batch:&Batch,selected:&[usize],consent:Consent)
    ->Result<Packet,SemanticError>{
    if !consent.synthetic_only||!consent.local_processing||!consent.approved{
        return Err(SemanticError::ConsentRequired);
    }
    let ids:BTreeSet<_>=selected.iter().copied().collect();
    if ids.is_empty()||ids.len()!=selected.len()||ids.len()>MAX_DOCS{return Err(SemanticError::InvalidSelection);}
    let mut documents=Vec::new();
    let mut anchors=Vec::new();
    for i in ids {
        let (a,t,s)=batch.semantic_material(i).ok_or(SemanticError::InvalidSelection)?;
        documents.push(InputDocument{reference:a.reference().into(),digest:a.digest().into(),title:t.into(),statement:s.into()});
        anchors.push(a);
    }
    let input=Input{version:VERSION,documents};
    let size=serde_json::to_vec(&input).map_err(|_|SemanticError::InvalidJson)?.len();
    if size>MAX_REQUEST_BYTES{return Err(SemanticError::RequestTooLarge);}
    let bytes=provider.propose(&input)?;
    validate(&input,&anchors,&bytes)
}
fn checked(input:&Input,anchors:&[Anchor],span:Span)->Result<Citation,SemanticError>{
    let idx=input.documents.iter().position(|d|d.reference==span.reference).ok_or(SemanticError::UnknownReference)?;
    let doc=&input.documents[idx];
    if doc.digest!=span.digest{return Err(SemanticError::DigestMismatch);}
    if span.start>=span.end||span.end-span.start>MAX_QUOTE_BYTES{return Err(SemanticError::InvalidSpan);}
    let actual=doc.statement.get(span.start..span.end).ok_or(SemanticError::InvalidSpan)?;
    if actual.trim().is_empty(){return Err(SemanticError::InvalidSpan);}
    if actual!=span.quote{return Err(SemanticError::QuoteMismatch);}
    Ok(Citation{anchor:anchors[idx].clone(),start:span.start,end:span.end})
}
fn validate(input:&Input,anchors:&[Anchor],bytes:&[u8])->Result<Packet,SemanticError>{
    if bytes.len()>MAX_REPLY_BYTES{return Err(SemanticError::ReplyTooLarge);}
    let wire:Wire=serde_json::from_slice(bytes).map_err(|_|SemanticError::InvalidJson)?;
    if wire.version!=VERSION{return Err(SemanticError::VersionMismatch);}
    if wire.issues.len().saturating_add(wire.relations.len())>MAX_PROPOSALS{return Err(SemanticError::TooManyProposals);}
    let mut issues=Vec::new();
    let mut relations=Vec::new();
    let mut seen=BTreeSet::new();
    for p in wire.issues{
        let citation=checked(input,anchors,p.span)?;
        // Same citation and category cannot carry competing posture labels.
        if !seen.insert((p.kind,citation.clone())){return Err(SemanticError::DuplicateProposal);}
        issues.push(Suggestion{kind:p.kind,posture:p.posture,citation});
    }
    let mut pairs=BTreeSet::new();
    for p in wire.relations{
        let left=checked(input,anchors,p.left)?;
        let right=checked(input,anchors,p.right)?;
        if left.anchor.reference()==right.anchor.reference(){return Err(SemanticError::InvalidPair);}
        let key=if left<=right{(left.clone(),right.clone())}else{(right.clone(),left.clone())};
        if !pairs.insert(key){return Err(SemanticError::DuplicateProposal);}
        relations.push(RelationSuggestion{kind:p.kind,left,right});
    }
    Ok(Packet{version:VERSION,issues,relations})
}
