//! Durable bounded synthetic scans. No background runner, network or model authority.
//! One cell per explicit step. Retry never overrides access denial or truncation.
use super::*;
use crate::{context::Cursor,storage::StoreError,legal_guard,content::Candidate};
use rusqlite::{params,Connection,OptionalExtension,TransactionBehavior};

const MAX_BATCHES:i64=32;
const MAX_SNAPSHOT:usize=4*1024*1024;
const RETENTION:u64=7*DAY;
#[derive(Debug)]
pub enum JournalError{
    Store(StoreError),History(HistoryError),InvalidId,Duplicate,Missing,Stale,
    Expired,InvalidSnapshot,Limit,NotReady,RetryForbidden,ConfirmationRequired,UnmatchedCandidate,
}
impl From<StoreError> for JournalError{fn from(e:StoreError)->Self{Self::Store(e)}}
impl From<HistoryError> for JournalError{fn from(e:HistoryError)->Self{Self::History(e)}}
impl From<rusqlite::Error> for JournalError{fn from(e:rusqlite::Error)->Self{Self::Store(e.into())}}
impl From<serde_json::Error> for JournalError{fn from(e:serde_json::Error)->Self{Self::Store(e.into())}}

#[derive(Debug,Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Slot{window:Window,source:String,result:Option<Report>}
#[derive(Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot{version:u32,plan:Plan,slots:Vec<Slot>}
#[derive(Debug,Serialize)]
pub struct Task{pub index:usize,pub window:Window,pub source_id:String,pub status:Option<RetrievalStatus>,pub retryable:bool}
#[derive(Debug,Serialize)]
pub struct Summary{pub cursor:Cursor,pub total_cells:usize,pub attempted_cells:usize,
    pub complete_cells:usize,pub expires_at:u64,pub tasks:Vec<Task>}
struct Loaded{cursor:Cursor,expires_at:u64,snapshot:Snapshot}

fn now()->Result<u64,JournalError>{Ok(legal_guard::unix_now().map_err(StoreError::from)?)}
fn status(slot:&Slot)->Option<RetrievalStatus>{
    slot.result.as_ref().map(|r|r.windows[0].cells[0].status)
}
fn complete(s:RetrievalStatus)->bool{matches!(s,RetrievalStatus::Found|RetrievalStatus::EmptyWithinScope)}
fn retryable(s:Option<RetrievalStatus>)->bool{
    matches!(s,None|Some(RetrievalStatus::Unavailable|RetrievalStatus::RateLimited|RetrievalStatus::Cooldown|RetrievalStatus::BudgetExhausted))
}
fn summary(v:&Loaded)->Summary{
    let tasks:Vec<_>=v.snapshot.slots.iter().enumerate().map(|(index,s)|Task{
        index,window:s.window,source_id:s.source.clone(),status:status(s),retryable:retryable(status(s))
    }).collect();
    Summary{cursor:v.cursor.clone(),total_cells:tasks.len(),
        attempted_cells:tasks.iter().filter(|t|t.status.is_some()).count(),
        complete_cells:tasks.iter().filter(|t|t.status.is_some_and(complete)).count(),
        expires_at:v.expires_at,tasks}
}
fn validate(s:&Snapshot)->Result<(),JournalError>{
    let p=&s.plan;let src:Vec<_>=p.sources.iter().map(String::as_str).collect();
    let tags:Vec<_>=p.tags.iter().map(String::as_str).collect();
    let rebuilt=Plan::new(p.from,p.through,p.width,&src,&tags,p.limit,p.quiet_seconds)?;
    if s.version!=1||rebuilt!=*p||s.slots.len()!=p.windows().len()*src.len(){return Err(JournalError::InvalidSnapshot);}
    let mut refs=BTreeMap::new();
    for (slot,(w,id)) in s.slots.iter().zip(p.windows().into_iter().flat_map(|w|src.iter().map(move |id|(w,*id)))){
        if slot.window!=w||slot.source!=id{return Err(JournalError::InvalidSnapshot);}
        let Some(r)=&slot.result else{continue;};
        if r.version!=1||r.from!=w.from||r.through!=w.through||r.quiet_seconds!=p.quiet_seconds
            ||r.source_ids!=vec![id.to_owned()]||r.tags!=p.tags||r.windows.len()!=1
            ||r.windows[0].window!=w||r.windows[0].cells.len()!=1||r.total_cells!=1
            ||r.remaining_requests>adapter::MAX_REQUESTS{return Err(JournalError::InvalidSnapshot);}
        let c=&r.windows[0].cells[0];
        let counts=match c.status{
            RetrievalStatus::Found=>c.returned>0&&c.matched==Some(c.returned),
            RetrievalStatus::EmptyWithinScope=>c.returned==0&&c.matched==Some(0),
            RetrievalStatus::Truncated=>c.returned==p.limit&&c.matched.is_some_and(|n|n>c.returned&&n<=adapter::MAX_FIXTURES),
            _=>c.returned==0&&c.matched.is_none(),
        };
        if !counts||c.source_id!=id||c.returned>p.limit||r.complete_cells!=(if complete(c.status){1}else{0})
            ||r.unclassified_hits!=r.windows[0].unclassified_hits
            ||r.markers.len().checked_add(r.unclassified_hits)!=Some(c.returned){return Err(JournalError::InvalidSnapshot);}
        let mut seen=BTreeSet::new();
        for m in &r.markers{
            Marker::new(&m.reference,&m.event_key,&m.scope_key,m.kind,m.role,m.published_at,m.incident_at)?;
            if m.published_at<w.from||m.published_at>w.through||!seen.insert(&m.reference){
                return Err(JournalError::InvalidSnapshot);
            }
            if refs.insert(m.reference.as_str(),m).is_some_and(|old|old!=m){return Err(JournalError::InvalidSnapshot);}
        }
    }
    if refs.len()>MAX_MARKERS{return Err(JournalError::Limit);}
    Ok(())
}
fn encode(s:&Snapshot)->Result<String,JournalError>{
    validate(s)?;let raw=serde_json::to_string(s)?;
    if raw.len()>MAX_SNAPSHOT{return Err(JournalError::Limit);}
    Ok(raw)
}
fn load(conn:&Connection,id:&str,at:u64)->Result<Loaded,JournalError>{
    if !token(id){return Err(JournalError::InvalidId);}
    let row:Option<(String,i64,u64,u64,i64)>=conn.query_row(
        "SELECT generation,revision,created_at,expires_at,length(CAST(payload AS BLOB)) FROM history_batch WHERE id=?1",
        [id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).optional()?;
    let (generation,revision,created,expires_at,len)=row.ok_or(JournalError::Missing)?;
    if at<created||at>=expires_at{return Err(JournalError::Expired);}
    if created.checked_add(RETENTION)!=Some(expires_at)||revision<1||generation.len()!=32
        ||!generation.bytes().all(|b|b.is_ascii_hexdigit())||len<0||len as usize>MAX_SNAPSHOT{
        return Err(JournalError::InvalidSnapshot);
    }
    let raw:String=conn.query_row("SELECT payload FROM history_batch WHERE id=?1",[id],|r|r.get(0))?;
    let snapshot:Snapshot=serde_json::from_str(&raw)?;
    validate(&snapshot)?;
    Ok(Loaded{cursor:Cursor{generation,revision},expires_at,snapshot})
}
fn check(v:&Loaded,expected:&Cursor)->Result<(),JournalError>{
    if &v.cursor!=expected{return Err(JournalError::Stale);}Ok(())
}
pub struct Journal<'a>{conn:&'a mut Connection}
impl<'a> Journal<'a>{
    pub(crate) fn new(conn:&'a mut Connection)->Self{Self{conn}}
    pub fn create(&mut self,id:&str,plan:Plan)->Result<Summary,JournalError>{
        if !token(id){return Err(JournalError::InvalidId);}
        let at=now()?;let expires=at.checked_add(RETENTION).ok_or(JournalError::Limit)?;
        let slots=plan.windows().into_iter().flat_map(|window|plan.sources.iter().map(move |source|Slot{
            window,source:source.clone(),result:None
        })).collect();
        let snapshot=Snapshot{version:1,plan,slots};
        let raw=encode(&snapshot)?;
        let tx=self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let exists:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM history_batch WHERE id=?1)",[id],|r|r.get(0))?;
        if exists{return Err(JournalError::Duplicate);}
        let count:i64=tx.query_row("SELECT count(*) FROM history_batch",[],|r|r.get(0))?;
        if count>=MAX_BATCHES{return Err(JournalError::Limit);}
        tx.execute("INSERT INTO history_batch(id,generation,revision,created_at,expires_at,payload)
            VALUES(?1,lower(hex(randomblob(16))),1,?2,?3,?4)",params![id,at,expires,raw])?;
        let v=load(&tx,id,at)?;tx.commit()?;Ok(summary(&v))
    }
    pub fn get(&self,id:&str)->Result<Summary,JournalError>{
        let tx=self.conn.unchecked_transaction()?;let v=load(&tx,id,now()?)?;
        tx.commit()?;Ok(summary(&v))
    }
    /// Explicit one-cell step. The caller owns the offline session and its budget.
    /// A failed transaction cannot refund any already consumed in-memory budget.
    pub fn step(&mut self,id:&str,expected:&Cursor,index:usize,session:&mut Session,catalog:&[Marker])
        ->Result<Summary,JournalError>{
        let tx=self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut v=load(&tx,id,now()?)?;check(&v,expected)?;
        let p=&v.snapshot.plan;
        let slot=v.snapshot.slots.get_mut(index).ok_or(JournalError::InvalidId)?;
        if !retryable(status(slot)){return Err(JournalError::RetryForbidden);}
        let tags:Vec<_>=p.tags.iter().map(String::as_str).collect();
        let plan=Plan::new(slot.window.from,slot.window.through,p.width,&[&slot.source],&tags,p.limit,p.quiet_seconds)?;
        slot.result=Some(scan(session,&plan,catalog)?);
        let raw=encode(&v.snapshot)?;
        if now()?>=v.expires_at{return Err(JournalError::Expired);}
        let next=v.cursor.revision.checked_add(1).ok_or(JournalError::Limit)?;
        tx.execute("UPDATE history_batch SET revision=?1,payload=?2 WHERE id=?3",params![next,raw,id])?;
        v.cursor.revision=next;tx.commit()?;Ok(summary(&v))
    }
    /// Report only after every cell has an observation. Incomplete coverage is explicit.
    /// remaining_requests is zero: no budget is carried across sessions.
    pub fn report(&self,id:&str,expected:&Cursor)->Result<Report,JournalError>{
        let tx=self.conn.unchecked_transaction()?;let v=load(&tx,id,now()?)?;check(&v,expected)?;
        let p=&v.snapshot.plan;let mut windows=Vec::new();let mut markers=BTreeMap::new();
        let mut complete_cells=0;let mut unclassified_hits=0;
        for chunk in v.snapshot.slots.chunks(p.sources.len()){
            let mut cells=Vec::new();let mut unknown=0;
            for slot in chunk{
                let r=slot.result.as_ref().ok_or(JournalError::NotReady)?;
                cells.push(r.windows[0].cells[0].clone());complete_cells+=r.complete_cells;unknown+=r.unclassified_hits;
                for m in &r.markers{markers.insert(m.reference.clone(),m.clone());}
            }
            unclassified_hits+=unknown;
            windows.push(ScanWindow{window:chunk[0].window,cells,unclassified_hits:unknown});
        }
        let report=Report{version:1,from:p.from,through:p.through,quiet_seconds:p.quiet_seconds,
            source_ids:p.sources.clone(),tags:p.tags.clone(),windows,markers:markers.into_values().collect(),
            complete_cells,total_cells:v.snapshot.slots.len(),remaining_requests:0,unclassified_hits};
        if serde_json::to_vec(&report)?.len()>MAX_BYTES{return Err(JournalError::Limit);}
        tx.commit()?;Ok(report)
    }
    /// Match a freshly parsed candidate to a retrieved promise. No historical
    /// digest exists in v1 markers; the human must compare the original material.
    /// The caller subsequently stages the candidate in Workspace and promotes it
    /// with a fresh case cursor. This is not a cross-batch/case transaction.
    pub fn review_candidate(&self,id:&str,expected:&Cursor,candidate:&Candidate,event:&str,scope:&str,confirmed:bool)
        ->Result<ReviewedCandidate,JournalError>{
        if !confirmed{return Err(JournalError::ConfirmationRequired);}
        let tx=self.conn.unchecked_transaction()?;let v=load(&tx,id,now()?)?;check(&v,expected)?;
        let found=v.snapshot.slots.iter().filter_map(|s|s.result.as_ref()).flat_map(|r|r.markers.iter()).any(|m|
            m.reference==candidate.reference()&&m.event_key==event&&m.scope_key==scope&&m.kind==candidate.kind()&&m.role==Role::Promise);
        if !found{return Err(JournalError::UnmatchedCandidate);}
        let result=ReviewedCandidate{candidate:candidate.clone(),event_key:event.into(),scope_key:scope.into()};
        tx.commit()?;Ok(result)
    }
    /// Explicit delete works even for an expired batch. Does not delete independently promoted cases.
    pub fn delete(&mut self,id:&str,expected:&Cursor)->Result<(),JournalError>{
        let tx=self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let n=tx.execute("DELETE FROM history_batch WHERE id=?1 AND generation=?2 AND revision=?3",
            params![id,expected.generation,expected.revision])?;
        if n!=1{return Err(JournalError::Stale);}
        tx.commit()?;Ok(())
    }
    pub fn purge_expired(&mut self)->Result<usize,JournalError>{
        let at=now()?;Ok(self.conn.execute("DELETE FROM history_batch WHERE expires_at<=?1",[at])?)
    }
}
pub struct ReviewedCandidate{pub candidate:Candidate,pub event_key:String,pub scope_key:String}
