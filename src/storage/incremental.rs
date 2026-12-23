//! Phase 6B: bounded, local-only incremental material fingerprints.
//! No document bodies, network calls, semantic claims, or automatic correction verdicts.
use super::StoreError;
use crate::{content::Anchor,context::Cursor,legal_guard};
use rusqlite::{params,Connection,OptionalExtension,Transaction,TransactionBehavior};
use serde::Serialize;
use std::collections::BTreeSet;
use url::Url;

pub const MAX_BATCH:usize=64;
pub const MAX_REFERENCES:i64=2048;
pub const MAX_OBSERVATIONS:i64=8192;
pub const MAX_REVIEWS:i64=4096;
const MAX_RECENT:usize=100;
const MAX_REFERENCE_BYTES:usize=1024;
const MAX_TIME:u64=i64::MAX as u64;

#[derive(Debug)]
pub enum TrackerError{
    Store(StoreError),InvalidInput,Stale,Missing,Limit,Clock,HistoryGap,
    ConfirmationRequired,SameMaterial,NotLatest,
}
impl From<StoreError> for TrackerError{fn from(e:StoreError)->Self{Self::Store(e)}}
impl From<rusqlite::Error> for TrackerError{fn from(e:rusqlite::Error)->Self{Self::Store(e.into())}}

#[derive(Debug,Clone,Copy,PartialEq,Eq,Serialize)]
pub enum ChangeKind{FirstSeen,Unchanged,Changed}
impl ChangeKind{
    fn key(self)->&'static str{match self{Self::FirstSeen=>"first_seen",Self::Unchanged=>"unchanged",Self::Changed=>"changed"}}
    fn parse(s:&str)->Result<Self,TrackerError>{match s{
        "first_seen"=>Ok(Self::FirstSeen),"unchanged"=>Ok(Self::Unchanged),"changed"=>Ok(Self::Changed),
        _=>Err(TrackerError::Store(StoreError::InvalidSnapshot)),
    }}
}
#[derive(Debug,Clone,Copy,PartialEq,Eq,Serialize)]
pub enum CorrectionDecision{Confirmed,Rejected}
impl CorrectionDecision{
    fn key(self)->&'static str{match self{Self::Confirmed=>"confirmed",Self::Rejected=>"rejected"}}
    fn parse(s:&str)->Result<Self,TrackerError>{match s{
        "confirmed"=>Ok(Self::Confirmed),"rejected"=>Ok(Self::Rejected),
        _=>Err(TrackerError::Store(StoreError::InvalidSnapshot)),
    }}
}
#[derive(Debug,Clone,Serialize)]
pub struct DuplicateOf{pub source_id:String,pub reference:String}
#[derive(Debug,Clone,Serialize)]
pub struct Observation{
    pub id:i64,pub revision:i64,pub source_id:String,pub reference:String,pub digest:String,
    pub observed_at:u64,pub change:ChangeKind,pub version:i64,pub previous_digest:Option<String>,
    pub duplicate_of:Option<DuplicateOf>,
}
#[derive(Debug,Clone,Serialize)]
pub struct CorrectionReview{
    pub id:i64,pub revision:i64,pub correction_observation_id:i64,pub superseded_observation_id:i64,
    pub correction_source_id:String,pub correction_reference:String,
    pub superseded_source_id:String,pub superseded_reference:String,
    pub decision:CorrectionDecision,pub reviewed_at:u64,
}
#[derive(Debug,Clone,Serialize)]
pub struct BatchResult{pub cursor:Cursor,pub observations:Vec<Observation>}
#[derive(Debug,Clone,Serialize)]
pub struct Snapshot{pub cursor:Cursor,pub history_floor:i64,pub tracked_references:i64,pub observations:i64,pub correction_reviews:i64}
#[derive(Debug,Clone,Serialize)]
pub struct TrackerDelta{pub cursor:Cursor,pub has_more:bool,pub observations:Vec<Observation>,pub corrections:Vec<CorrectionReview>}
#[derive(Debug,Clone,Serialize)]
pub struct PruneResult{pub cursor:Cursor,pub deleted_observations:usize}

fn token(s:&str)->bool{
    !s.is_empty()&&s.len()<=64&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_'|b'.'))
}
fn valid_reference(s:&str)->bool{
    if s.is_empty()||s.len()>MAX_REFERENCE_BYTES||s.chars().any(|c|c.is_control()||c.is_whitespace()){return false;}
    if let Some(rest)=s.strip_prefix("synthetic:"){return !rest.is_empty()&&rest.len()<=96&&rest.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_'|b'.'));}
    let Ok(u)=Url::parse(s) else{return false;};
    u.scheme()=="https"&&u.host_str().is_some()&&u.username().is_empty()&&u.password().is_none()
        &&u.query().is_none()&&u.fragment().is_none()&&u.port().is_none()&&u.as_str()==s
}
fn valid_digest(s:&str)->bool{s.len()==64&&s.bytes().all(|b|b.is_ascii_hexdigit())}
fn validate_anchor(a:&Anchor)->Result<(),TrackerError>{
    if !valid_reference(a.reference())||!valid_digest(a.digest()){return Err(TrackerError::InvalidInput);}Ok(())
}
fn now()->Result<u64,TrackerError>{
    let t=legal_guard::unix_now().map_err(|_|TrackerError::Clock)?;
    if t>MAX_TIME{return Err(TrackerError::Clock);}Ok(t)
}
fn valid_cursor(c:&Cursor)->bool{
    c.revision>=1&&c.generation.len()==32&&c.generation.bytes().all(|b|b.is_ascii_hexdigit())
}
fn read_cursor(conn:&Connection)->Result<Cursor,TrackerError>{
    let (generation,revision):(String,i64)=conn.query_row(
        "SELECT generation,revision FROM material_tracker_meta WHERE id=1",[],|r|Ok((r.get(0)?,r.get(1)?)))?;
    let c=Cursor{generation,revision};
    if !valid_cursor(&c){return Err(TrackerError::Store(StoreError::InvalidSnapshot));}Ok(c)
}
fn read_floor(conn:&Connection)->Result<i64,TrackerError>{
    let floor:i64=conn.query_row("SELECT history_floor FROM material_tracker_meta WHERE id=1",[],|r|r.get(0))?;
    let cursor=read_cursor(conn)?;
    if floor<1||floor>cursor.revision{return Err(TrackerError::Store(StoreError::InvalidSnapshot));}Ok(floor)
}
fn mark_floor(tx:&Transaction<'_>,cursor:&Cursor)->Result<(),TrackerError>{
    let n=tx.execute("UPDATE material_tracker_meta SET history_floor=?1 WHERE id=1 AND generation=?2 AND revision=?1",
        params![cursor.revision,cursor.generation])?;
    if n!=1{return Err(TrackerError::Stale);}Ok(())
}
fn check(current:&Cursor,expected:&Cursor)->Result<(),TrackerError>{
    if current!=expected{return Err(TrackerError::Stale);}Ok(())
}
fn bump(tx:&Transaction<'_>,current:&Cursor)->Result<i64,TrackerError>{
    let next=current.revision.checked_add(1).ok_or(TrackerError::Limit)?;
    let n=tx.execute("UPDATE material_tracker_meta SET revision=?1 WHERE id=1 AND generation=?2 AND revision=?3",
        params![next,current.generation,current.revision])?;
    if n!=1{return Err(TrackerError::Stale);}Ok(next)
}
fn duplicate(tx:&Transaction<'_>,source:&str,reference:&str,digest:&str)->Result<Option<DuplicateOf>,TrackerError>{
    let row:Option<(String,String)>=tx.query_row(
        "SELECT source_id,source_ref FROM material_observation
         WHERE digest=?1 AND NOT(source_id=?2 AND source_ref=?3) ORDER BY id LIMIT 1",
        params![digest,source,reference],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
    Ok(row.map(|(source_id,reference)|DuplicateOf{source_id,reference}))
}
fn parse_observation(row:&rusqlite::Row<'_>)->rusqlite::Result<Observation>{
    let duplicate_source:Option<String>=row.get(9)?;
    let duplicate_reference:Option<String>=row.get(10)?;
    let duplicate_of=match(duplicate_source,duplicate_reference){
        (Some(source_id),Some(reference))=>Some(DuplicateOf{source_id,reference}),
        _=>None,
    };
    let change:String=row.get(6)?;
    Ok(Observation{
        id:row.get(0)?,revision:row.get(1)?,source_id:row.get(2)?,reference:row.get(3)?,
        digest:row.get(4)?,observed_at:row.get(5)?,change:ChangeKind::parse(&change)
            .map_err(|_|rusqlite::Error::InvalidQuery)?,
        version:row.get(7)?,previous_digest:row.get(8)?,duplicate_of,
    })
}
fn parse_correction(r:&rusqlite::Row<'_>)->rusqlite::Result<CorrectionReview>{
    let decision:String=r.get(8)?;
    let decision=CorrectionDecision::parse(&decision).map_err(|_|rusqlite::Error::InvalidQuery)?;
    Ok(CorrectionReview{id:r.get(0)?,revision:r.get(1)?,correction_observation_id:r.get(2)?,
        superseded_observation_id:r.get(3)?,correction_source_id:r.get(4)?,correction_reference:r.get(5)?,
        superseded_source_id:r.get(6)?,superseded_reference:r.get(7)?,decision,reviewed_at:r.get(9)?})
}
const OBS_COLUMNS:&str="id,revision,source_id,source_ref,digest,observed_at,change_kind,version,previous_digest,duplicate_source_id,duplicate_reference";

pub struct Tracker<'a>{conn:&'a mut Connection}
impl<'a> Tracker<'a>{
    pub(super) fn new(conn:&'a mut Connection)->Self{Self{conn}}
    pub fn cursor(&self)->Result<Cursor,TrackerError>{read_cursor(self.conn)}
    pub fn snapshot(&self)->Result<Snapshot,TrackerError>{
        let tx=self.conn.unchecked_transaction()?;let cursor=read_cursor(&tx)?;let history_floor=read_floor(&tx)?;
        let tracked_references=tx.query_row("SELECT count(*) FROM material_head",[],|r|r.get(0))?;
        let observations=tx.query_row("SELECT count(*) FROM material_observation",[],|r|r.get(0))?;
        let correction_reviews=tx.query_row("SELECT count(*) FROM material_correction_review",[],|r|r.get(0))?;
        tx.commit()?;Ok(Snapshot{cursor,history_floor,tracked_references,observations,correction_reviews})
    }
    /// Atomically records one parser batch. Exact digest matches are duplicate candidates,
    /// not proof of syndication. Only fingerprints and canonical references are persisted.
    pub fn observe_batch(&mut self,expected:&Cursor,source_id:&str,anchors:&[Anchor])
        ->Result<BatchResult,TrackerError>{
        if !token(source_id)||anchors.is_empty()||anchors.len()>MAX_BATCH{return Err(TrackerError::InvalidInput);}
        let mut refs=BTreeSet::new();
        for a in anchors{validate_anchor(a)?;if !refs.insert(a.reference().to_owned()){return Err(TrackerError::InvalidInput);}}
        let at=now()?;let tx=self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut cursor=read_cursor(&tx)?;check(&cursor,expected)?;
        let mut observations=Vec::with_capacity(anchors.len());
        for anchor in anchors{
            let old:Option<(String,i64,u64)>=tx.query_row(
                "SELECT digest,version,last_seen_at FROM material_head WHERE source_id=?1 AND source_ref=?2",
                params![source_id,anchor.reference()],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
            let (change,version,previous_digest)=match old{
                None=>{
                    let count:i64=tx.query_row("SELECT count(*) FROM material_head",[],|r|r.get(0))?;
                    if count>=MAX_REFERENCES{return Err(TrackerError::Limit);}
                    (ChangeKind::FirstSeen,1,None)
                }
                Some((_,_,last_seen)) if at<last_seen=>return Err(TrackerError::Clock),
                Some((digest,version,_)) if digest==anchor.digest()=>(ChangeKind::Unchanged,version,None),
                Some((digest,version,_))=>(ChangeKind::Changed,version.checked_add(1).ok_or(TrackerError::Limit)?,Some(digest)),
            };
            let count:i64=tx.query_row("SELECT count(*) FROM material_observation",[],|r|r.get(0))?;
            if count>=MAX_OBSERVATIONS{return Err(TrackerError::Limit);}
            let duplicate=duplicate(&tx,source_id,anchor.reference(),anchor.digest())?;
            let revision=bump(&tx,&cursor)?;cursor.revision=revision;
            tx.execute("INSERT INTO material_observation(revision,source_id,source_ref,digest,observed_at,
                change_kind,version,previous_digest,duplicate_source_id,duplicate_reference)
                VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                params![revision,source_id,anchor.reference(),anchor.digest(),at,change.key(),version,
                    previous_digest,duplicate.as_ref().map(|d|d.source_id.as_str()),
                    duplicate.as_ref().map(|d|d.reference.as_str())])?;
            let id=tx.last_insert_rowid();
            tx.execute("INSERT INTO material_head(source_id,source_ref,digest,version,first_seen_at,last_seen_at,last_observation_id)
                VALUES(?1,?2,?3,?4,?5,?5,?6)
                ON CONFLICT(source_id,source_ref) DO UPDATE SET digest=excluded.digest,version=excluded.version,
                last_seen_at=excluded.last_seen_at,last_observation_id=excluded.last_observation_id",
                params![source_id,anchor.reference(),anchor.digest(),version,at,id])?;
            observations.push(Observation{id,revision,source_id:source_id.into(),reference:anchor.reference().into(),
                digest:anchor.digest().into(),observed_at:at,change,version,previous_digest,duplicate_of:duplicate});
        }
        tx.commit()?;Ok(BatchResult{cursor,observations})
    }
    pub fn observe(&mut self,expected:&Cursor,source_id:&str,anchor:&Anchor)->Result<BatchResult,TrackerError>{
        self.observe_batch(expected,source_id,std::slice::from_ref(anchor))
    }
    /// Incremental dashboard read. Destructive cleanup advances history_floor;
    /// clients behind that floor must request a full snapshot.
    pub fn delta_since(&self,since:&Cursor,limit:usize)->Result<TrackerDelta,TrackerError>{
        if limit==0||limit>MAX_RECENT{return Err(TrackerError::InvalidInput);}
        let tx=self.conn.unchecked_transaction()?;let cursor=read_cursor(&tx)?;let floor=read_floor(&tx)?;
        if since.generation!=cursor.generation||since.revision>cursor.revision{return Err(TrackerError::Stale);}
        if since.revision<floor{return Err(TrackerError::HistoryGap);}
        let sql=format!("SELECT {OBS_COLUMNS} FROM material_observation WHERE revision>?1 ORDER BY revision LIMIT ?2");
        let observations={
            let mut stmt=tx.prepare(&sql)?;
            let rows=stmt.query_map(params![since.revision,(limit+1) as i64],parse_observation)?;
            rows.collect::<Result<Vec<_>,_>>().map_err(StoreError::from)?
        };
        let corrections={
            let mut stmt=tx.prepare("SELECT r.id,r.revision,r.correction_observation_id,r.superseded_observation_id,
                n.source_id,n.source_ref,o.source_id,o.source_ref,r.decision,r.reviewed_at FROM material_correction_review r
                JOIN material_observation n ON n.id=r.correction_observation_id
                JOIN material_observation o ON o.id=r.superseded_observation_id
                WHERE r.revision>?1 ORDER BY r.revision LIMIT ?2")?;
            let rows=stmt.query_map(params![since.revision,(limit+1) as i64],parse_correction)?;
            rows.collect::<Result<Vec<_>,_>>().map_err(StoreError::from)?
        };
        let mut revisions:Vec<i64>=observations.iter().map(|o|o.revision)
            .chain(corrections.iter().map(|c|c.revision)).collect();
        revisions.sort_unstable();
        let has_more=revisions.len()>limit;
        let next_revision=if has_more{revisions[limit-1]}else{cursor.revision};
        let mut next=cursor.clone();next.revision=next_revision;
        let observations=observations.into_iter().filter(|o|o.revision<=next_revision).collect();
        let corrections=corrections.into_iter().filter(|c|c.revision<=next_revision).collect();
        tx.commit()?;Ok(TrackerDelta{cursor:next,has_more,observations,corrections})
    }
    pub fn recent(&self,limit:usize)->Result<Vec<Observation>,TrackerError>{
        if limit==0||limit>MAX_RECENT{return Err(TrackerError::InvalidInput);}
        let tx=self.conn.unchecked_transaction()?;
        let sql=format!("SELECT {OBS_COLUMNS} FROM material_observation ORDER BY revision DESC LIMIT ?1");
        let mut stmt=tx.prepare(&sql)?;
        let rows=stmt.query_map([limit as i64],parse_observation)?;
        let out=rows.collect::<Result<Vec<_>,_>>().map_err(StoreError::from)?;
        drop(stmt);tx.commit()?;Ok(out)
    }
    /// Records a reviewer-declared relation; the engine never infers corrections.
    pub fn review_correction(&mut self,expected:&Cursor,correction_id:i64,superseded_id:i64,
        decision:CorrectionDecision,confirmed:bool)->Result<CorrectionReview,TrackerError>{
        if !confirmed{return Err(TrackerError::ConfirmationRequired);}
        if correction_id<=0||superseded_id<=0||correction_id==superseded_id{return Err(TrackerError::InvalidInput);}
        let at=now()?;let tx=self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let cursor=read_cursor(&tx)?;check(&cursor,expected)?;
        let new:Option<(String,String,String,i64)>=tx.query_row(
            "SELECT source_id,source_ref,digest,version FROM material_observation WHERE id=?1",[correction_id],
            |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;
        let old:Option<(String,String,String,i64)>=tx.query_row(
            "SELECT source_id,source_ref,digest,version FROM material_observation WHERE id=?1",[superseded_id],
            |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;
        let (new_source,new_ref,new_digest,new_version)=new.ok_or(TrackerError::Missing)?;
        let (old_source,old_ref,old_digest,old_version)=old.ok_or(TrackerError::Missing)?;
        if new_digest==old_digest{return Err(TrackerError::SameMaterial);}
        if new_source==old_source&&new_ref==old_ref&&new_version<=old_version{return Err(TrackerError::InvalidInput);}
        let latest:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM material_head WHERE source_id=?1
            AND source_ref=?2 AND last_observation_id=?3)",params![new_source,new_ref,correction_id],|r|r.get(0))?;
        if !latest{return Err(TrackerError::NotLatest);}
        let count:i64=tx.query_row("SELECT count(*) FROM material_correction_review",[],|r|r.get(0))?;
        if count>=MAX_REVIEWS{return Err(TrackerError::Limit);}
        let revision=bump(&tx,&cursor)?;
        tx.execute("INSERT INTO material_correction_review(revision,correction_observation_id,
            superseded_observation_id,decision,reviewed_at) VALUES(?1,?2,?3,?4,?5)",
            params![revision,correction_id,superseded_id,decision.key(),at])?;
        let id=tx.last_insert_rowid();tx.commit()?;
        Ok(CorrectionReview{id,revision,correction_observation_id:correction_id,
            superseded_observation_id:superseded_id,correction_source_id:new_source,correction_reference:new_ref,
            superseded_source_id:old_source,superseded_reference:old_ref,decision,reviewed_at:at})
    }
    pub fn corrections(&self,limit:usize)->Result<Vec<CorrectionReview>,TrackerError>{
        if limit==0||limit>MAX_RECENT{return Err(TrackerError::InvalidInput);}
        let tx=self.conn.unchecked_transaction()?;
        let mut stmt=tx.prepare("SELECT r.id,r.revision,r.correction_observation_id,r.superseded_observation_id,
            n.source_id,n.source_ref,o.source_id,o.source_ref,r.decision,r.reviewed_at FROM material_correction_review r
            JOIN material_observation n ON n.id=r.correction_observation_id
            JOIN material_observation o ON o.id=r.superseded_observation_id
            ORDER BY r.revision DESC LIMIT ?1")?;
        let rows=stmt.query_map([limit as i64],parse_correction)?;
        let out=rows.collect::<Result<Vec<_>,_>>().map_err(StoreError::from)?;
        drop(stmt);tx.commit()?;Ok(out)
    }
    /// Explicitly erases tracker metadata for one reference. Independent case provenance remains.
    pub fn forget_reference(&mut self,expected:&Cursor,source_id:&str,reference:&str)
        ->Result<Cursor,TrackerError>{
        if !token(source_id)||!valid_reference(reference){return Err(TrackerError::InvalidInput);}
        let tx=self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let cursor=read_cursor(&tx)?;check(&cursor,expected)?;
        let exists:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM material_head WHERE source_id=?1 AND source_ref=?2)",
            params![source_id,reference],|r|r.get(0))?;
        if !exists{return Err(TrackerError::Missing);}
        tx.execute("UPDATE material_observation SET duplicate_source_id=NULL,duplicate_reference=NULL
            WHERE duplicate_source_id=?1 AND duplicate_reference=?2",params![source_id,reference])?;
        tx.execute("DELETE FROM material_observation WHERE source_id=?1 AND source_ref=?2",params![source_id,reference])?;
        tx.execute("DELETE FROM material_head WHERE source_id=?1 AND source_ref=?2",params![source_id,reference])?;
        let mut next=cursor.clone();next.revision=bump(&tx,&cursor)?;mark_floor(&tx,&next)?;
        tx.commit()?;Ok(next)
    }
    /// Prunes old observations but preserves each reference's current head observation.
    /// cutoff must be an explicit past UTC epoch; no automatic retention daemon.
    pub fn prune_before(&mut self,expected:&Cursor,cutoff:u64)->Result<PruneResult,TrackerError>{
        let at=now()?;if cutoff>at||cutoff>MAX_TIME{return Err(TrackerError::InvalidInput);}
        let tx=self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let cursor=read_cursor(&tx)?;check(&cursor,expected)?;
        let deleted=tx.execute("DELETE FROM material_observation WHERE observed_at<?1
            AND id NOT IN (SELECT last_observation_id FROM material_head)",[cutoff])?;
        let mut next=cursor.clone();
        if deleted>0{next.revision=bump(&tx,&cursor)?;mark_floor(&tx,&next)?;}
        tx.commit()?;Ok(PruneResult{cursor:next,deleted_observations:deleted})
    }
}
