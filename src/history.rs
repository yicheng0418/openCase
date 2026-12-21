//! Phase 5A: bounded offline history scans. All timestamps are UTC epoch seconds.
//! No automatic event creation, evidence admission, attention measurement or closure.
use crate::{adapter::{self,Session,Scope,RetrievalStatus},content::IssueKind};
use serde::{Serialize,Deserialize};
pub mod journal;
use std::collections::{BTreeMap,BTreeSet};

pub const DAY:u64=86400;
pub const MAX_RANGE:u64=5*366*DAY;
pub const MAX_WINDOWS:usize=64;
pub const MAX_SOURCES:usize=8;
pub const MAX_LIMIT:usize=16;
pub const MAX_MARKERS:usize=512;
pub const MAX_BYTES:usize=256*1024;

#[derive(Debug)]
pub enum HistoryError{InvalidPlan,InvalidMarker,DuplicateMarker,ReferenceConflict,TooLarge,Adapter(adapter::AdapterError)}
impl From<adapter::AdapterError> for HistoryError{fn from(e:adapter::AdapterError)->Self{Self::Adapter(e)}}
fn token(s:&str)->bool{
    !s.is_empty()&&s.len()<=64&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_'|b'.'))
}
fn reference(s:&str)->bool{
    s.strip_prefix("synthetic:").is_some_and(|v| !v.is_empty()&&v.len()<=96&&v.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_'|b'.')))
}
#[derive(Debug,Clone,Copy,PartialEq,Eq,Serialize,Deserialize)]
pub enum Role{Promise,ProgressClaim,CompletionClaim,Correction}
#[derive(Debug,Clone,PartialEq,Eq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Marker{
    reference:String,event_key:String,scope_key:String,kind:IssueKind,role:Role,published_at:u64,
    incident_at:Option<u64>,
}
impl Marker{
    /// Metadata explicitly declared by a local reviewer for synthetic fixtures.
    /// It is not inferred from the publication date and is not verified fact.
    pub fn new(r:&str,event:&str,scope:&str,kind:IssueKind,role:Role,published_at:u64,incident_at:Option<u64>)
        ->Result<Self,HistoryError>{
        if !reference(r)||!token(event)||!token(scope)||incident_at.is_some_and(|t|t>published_at){
            return Err(HistoryError::InvalidMarker);
        }
        Ok(Self{reference:r.into(),event_key:event.into(),scope_key:scope.into(),kind,role,published_at,incident_at})
    }
}
#[derive(Debug,Clone,Copy,PartialEq,Eq,Serialize,Deserialize)]
pub struct Window{pub from:u64,pub through:u64}
#[derive(Debug,Clone,PartialEq,Eq,Serialize)]
pub struct Plan{from:u64,through:u64,width:u64,sources:Vec<String>,tags:Vec<String>,limit:usize,quiet_seconds:u64}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlanWire{from:u64,through:u64,width:u64,sources:Vec<String>,tags:Vec<String>,limit:usize,quiet_seconds:u64}
impl<'de> Deserialize<'de> for Plan{
    fn deserialize<D:serde::Deserializer<'de>>(d:D)->Result<Self,D::Error>{
        let p=PlanWire::deserialize(d)?;
        let sources:Vec<_>=p.sources.iter().map(String::as_str).collect();
        let tags:Vec<_>=p.tags.iter().map(String::as_str).collect();
        Self::new(p.from,p.through,p.width,&sources,&tags,p.limit,p.quiet_seconds)
            .map_err(|_|serde::de::Error::custom("invalid history plan"))
    }
}
impl Plan{
    /// Range is inclusive. Window width is elapsed seconds, not a calendar month.
    pub fn new(from:u64,through:u64,width:u64,sources:&[&str],tags:&[&str],limit:usize,quiet_seconds:u64)
        ->Result<Self,HistoryError>{
        let span=through.checked_sub(from).and_then(|v|v.checked_add(1)).ok_or(HistoryError::InvalidPlan)?;
        if span>MAX_RANGE||width<DAY||width>MAX_RANGE||quiet_seconds<DAY||quiet_seconds>MAX_RANGE||
            sources.is_empty()||sources.len()>MAX_SOURCES||sources.iter().any(|s|!token(s))||
            sources.iter().copied().collect::<BTreeSet<_>>().len()!=sources.len()||
            tags.is_empty()||tags.len()>16||tags.iter().any(|s|!token(s))||
            limit==0||limit>MAX_LIMIT||(span-1)/width+1>MAX_WINDOWS as u64{
            return Err(HistoryError::InvalidPlan);
        }
        let mut sources:Vec<String>=sources.iter().map(|s|(*s).into()).collect();sources.sort();
        let tags=tags.iter().map(|s|s.to_ascii_lowercase()).collect::<BTreeSet<_>>().into_iter().collect();
        Ok(Self{from,through,width,sources,tags,limit,quiet_seconds})
    }
    pub fn windows(&self)->Vec<Window>{
        let mut out=Vec::new();let mut start=self.from;
        loop{
            let end=start.saturating_add(self.width-1).min(self.through);
            out.push(Window{from:start,through:end});
            if end==self.through{break;}
            start=end+1;
        }
        out
    }
}
#[derive(Debug,Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cell{
    source_id:String,status:RetrievalStatus,returned:usize,matched:Option<usize>,
}
#[derive(Debug,Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScanWindow{
    window:Window,cells:Vec<Cell>,unclassified_hits:usize,
}
#[derive(Debug,Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report{
    version:u32,from:u64,through:u64,quiet_seconds:u64,source_ids:Vec<String>,tags:Vec<String>,
    windows:Vec<ScanWindow>,markers:Vec<Marker>,complete_cells:usize,total_cells:usize,
    remaining_requests:u32,unclassified_hits:usize,
}
/// Complete means only that this particular offline source/window query was
/// not truncated or blocked. Not a claim of complete archival or web coverage.
pub fn scan(session:&mut Session,plan:&Plan,catalog:&[Marker])->Result<Report,HistoryError>{
    if catalog.len()>MAX_MARKERS{return Err(HistoryError::TooLarge);}
    let mut known=BTreeMap::new();
    for marker in catalog{
        Marker::new(&marker.reference,&marker.event_key,&marker.scope_key,marker.kind,marker.role,marker.published_at,marker.incident_at)?;
        if known.insert(marker.reference.as_str(),marker).is_some(){return Err(HistoryError::DuplicateMarker);}
    }
    let sources:Vec<&str>=plan.sources.iter().map(String::as_str).collect();
    let tags:Vec<&str>=plan.tags.iter().map(String::as_str).collect();
    let mut windows=Vec::new();let mut matched=BTreeMap::new();let mut observed=BTreeMap::new();
    let mut complete=0;let mut unknown=0;let mut remaining=0;
    for window in plan.windows(){
        let packet=session.search(&sources,&Scope::new(&tags,window.from,window.through,plan.limit)?)?;
        remaining=packet.remaining_requests;
        let mut unclassified=0;
        for hit in &packet.candidates{
            let r=hit.reference();let t=hit.timestamp();
            if observed.insert(r.to_owned(),t).is_some_and(|old|old!=t){return Err(HistoryError::ReferenceConflict);}
            if let Some(m)=known.get(r){
                if m.published_at!=t{return Err(HistoryError::ReferenceConflict);}
                matched.insert(r.to_owned(),(*m).clone());
            }else{unclassified+=1;}
        }
        unknown+=unclassified;
        let cells=packet.coverage.into_iter().map(|c|{
            if matches!(c.status,RetrievalStatus::Found|RetrievalStatus::EmptyWithinScope){complete+=1;}
            Cell{source_id:c.source_id,status:c.status,returned:c.returned,matched:c.matched}
        }).collect();
        windows.push(ScanWindow{window,cells,unclassified_hits:unclassified});
    }
    let total=windows.len()*sources.len();
    let report=Report{version:1,from:plan.from,through:plan.through,quiet_seconds:plan.quiet_seconds,
        source_ids:plan.sources.clone(),tags:plan.tags.clone(),windows,markers:matched.into_values().collect(),
        complete_cells:complete,total_cells:total,remaining_requests:remaining,unclassified_hits:unknown};
    if serde_json::to_vec(&report).map_err(|_|HistoryError::TooLarge)?.len()>MAX_BYTES{return Err(HistoryError::TooLarge);}
    Ok(report)
}
