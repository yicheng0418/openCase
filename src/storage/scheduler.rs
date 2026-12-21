//! Explicit local periodic review queue. No search worker, external execution,
//! automatic evidence acceptance, case mutation, or background service.
use super::{load,check_current,StoreError};
use crate::{context::Cursor,legal_guard,State};
use rusqlite::{params,Connection,OptionalExtension,TransactionBehavior};
use serde::{Serialize,Deserialize};

pub const DAY:u64=86400;
pub const LEASE_SECONDS:u64=900;
pub const MAX_ATTEMPTS:u8=3;
const MAX_SCHEDULES:i64=256;
const MAX_TIME:u64=i64::MAX as u64;

#[derive(Debug)]
pub enum ScheduleError{
    Store(StoreError),InvalidInput,Duplicate,Missing,Stale,Limit,NotDue,
    InvalidTransition,LeaseExpired,CaseChanged,Clock,InvalidSnapshot,
}
impl From<StoreError> for ScheduleError{fn from(e:StoreError)->Self{Self::Store(e)}}
impl From<rusqlite::Error> for ScheduleError{fn from(e:rusqlite::Error)->Self{Self::Store(e.into())}}
impl From<serde_json::Error> for ScheduleError{fn from(e:serde_json::Error)->Self{Self::Store(e.into())}}

#[derive(Debug,Clone,Copy,PartialEq,Eq,Serialize,Deserialize)]
pub enum Status{Ready,Claimed,Paused}
#[derive(Debug,Clone,Copy,PartialEq,Eq,Serialize,Deserialize)]
pub enum Outcome{
    MaterialFound,NoPublicResult,TemporaryFailure,AccessBlocked,LeaseAbandoned,
}
#[derive(Debug,Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Data{
    interval_days:u16,due_at:u64,status:Status,attempts:u8,
    lease_until:Option<u64>,claim_case:Option<Cursor>,
    last_outcome:Option<Outcome>,last_observed_at:Option<u64>,
}
#[derive(Debug,Clone,Serialize)]
pub struct Task{
    pub id:String,pub cursor:Cursor,pub case_id:String,pub issue_id:String,
    pub interval_days:u16,pub due_at:u64,pub status:Status,pub attempts:u8,
    pub lease_until:Option<u64>,pub claim_case:Option<Cursor>,
    pub last_outcome:Option<Outcome>,pub last_observed_at:Option<u64>,
}
struct Row{id:String,cursor:Cursor,case_id:String,issue_id:String,data:Data}
impl Row{
    fn task(&self)->Task{
        let d=&self.data;
        Task{id:self.id.clone(),cursor:self.cursor.clone(),case_id:self.case_id.clone(),issue_id:self.issue_id.clone(),
            interval_days:d.interval_days,due_at:d.due_at,status:d.status,attempts:d.attempts,
            lease_until:d.lease_until,claim_case:d.claim_case.clone(),
            last_outcome:d.last_outcome,last_observed_at:d.last_observed_at}
    }
}
fn token(s:&str)->bool{
    !s.is_empty()&&s.len()<=96&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_'|b'.'))
}
fn time()->Result<u64,ScheduleError>{
    let t=legal_guard::unix_now().map_err(StoreError::from)?;
    if t>MAX_TIME{return Err(ScheduleError::Clock);}Ok(t)
}
fn plus(t:u64,delta:u64)->Result<u64,ScheduleError>{
    t.checked_add(delta).filter(|n|*n<=MAX_TIME).ok_or(ScheduleError::Clock)
}
fn valid_cursor(c:&Cursor)->bool{
    c.revision>=1&&c.generation.len()==32&&c.generation.bytes().all(|b|b.is_ascii_hexdigit())
}
fn validate(d:&Data)->Result<(),ScheduleError>{
    if !(1..=365).contains(&d.interval_days)||d.due_at>MAX_TIME||d.attempts>MAX_ATTEMPTS
        ||d.last_outcome.is_some()!=d.last_observed_at.is_some()
        ||d.last_observed_at.is_some_and(|t|t>MAX_TIME)
        ||(d.status==Status::Ready&&d.attempts>=MAX_ATTEMPTS)
        ||(d.status==Status::Claimed&&(d.attempts==0
            ||!d.lease_until.is_some_and(|t|t<=MAX_TIME&&t>d.due_at)
            ||!d.claim_case.as_ref().is_some_and(valid_cursor)))
        ||(d.status!=Status::Claimed&&(d.lease_until.is_some()||d.claim_case.is_some())){
        return Err(ScheduleError::InvalidSnapshot);
    }Ok(())
}
fn read(conn:&Connection,id:&str)->Result<Row,ScheduleError>{
    if !token(id){return Err(ScheduleError::InvalidInput);}
    let r:Option<(String,i64,String,String,String)>=conn.query_row(
        "SELECT generation,revision,case_id,issue_id,payload FROM review_schedule WHERE id=?1",
        [id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).optional()?;
    let(generation,revision,case_id,issue_id,raw)=r.ok_or(ScheduleError::Missing)?;
    let cursor=Cursor{generation,revision};
    if raw.len()>4096||!valid_cursor(&cursor)||!token(&case_id)||!token(&issue_id){
        return Err(ScheduleError::InvalidSnapshot);
    }
    let data:Data=serde_json::from_str(&raw)?;validate(&data)?;
    Ok(Row{id:id.into(),cursor,case_id,issue_id,data})
}
fn check(row:&Row,cursor:&Cursor)->Result<(),ScheduleError>{
    if &row.cursor!=cursor{return Err(ScheduleError::Stale);}Ok(())
}
fn case_cursor(conn:&Connection,case_id:&str,issue_id:&str,at:u64)->Result<Cursor,ScheduleError>{
    let v=load(conn,case_id)?.ok_or(StoreError::MissingCase)?;
    check_current(&v.case,at)?;
    if v.case.issues().find(|i|i.id()==issue_id).ok_or(ScheduleError::InvalidInput)?.state()==State::NotApplicable{
        return Err(ScheduleError::InvalidTransition);
    }
    let generation:String=conn.query_row("SELECT generation FROM case_identity WHERE case_id=?1",[case_id],|r|r.get(0))?;
    let cur=Cursor{generation,revision:v.revision};
    if !valid_cursor(&cur){return Err(ScheduleError::InvalidSnapshot);}Ok(cur)
}
fn save(conn:&Connection,row:&mut Row)->Result<(),ScheduleError>{
    validate(&row.data)?;
    let rev=row.cursor.revision.checked_add(1).ok_or(ScheduleError::Limit)?;
    let n=conn.execute("UPDATE review_schedule SET revision=?1,payload=?2 WHERE id=?3 AND generation=?4 AND revision=?5",
        params![rev,serde_json::to_string(&row.data)?,row.id,row.cursor.generation,row.cursor.revision])?;
    if n!=1{return Err(ScheduleError::Stale);}row.cursor.revision=rev;Ok(())
}
fn retry(d:&mut Data,at:u64,outcome:Outcome)->Result<(),ScheduleError>{
    d.last_outcome=Some(outcome);d.last_observed_at=Some(at);
    d.lease_until=None;d.claim_case=None;
    if d.attempts>=MAX_ATTEMPTS{d.status=Status::Paused;d.due_at=at;}
    else{
        d.status=Status::Ready;
        d.due_at=plus(at,3600*u64::from(d.attempts.max(1)))?;
    }Ok(())
}
pub struct Scheduler<'a>{conn:&'a mut Connection}
impl<'a> Scheduler<'a>{
    pub(super) fn new(conn:&'a mut Connection)->Self{Self{conn}}
    /// A plan is a user opt-in for a specific existing issue; no automatic plan creation.
    pub fn create(&mut self,id:&str,case_id:&str,issue_id:&str,expected_case:&Cursor,
        interval_days:u16,first_due:u64,confirmed:bool)->Result<Task,ScheduleError>{
        if !confirmed||!token(id)||!token(case_id)||!token(issue_id)||!(1..=365).contains(&interval_days){
            return Err(ScheduleError::InvalidInput);
        }
        let at=time()?;
        if first_due>plus(at,365*DAY)?{return Err(ScheduleError::InvalidInput);}
        let tx=self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if case_cursor(&tx,case_id,issue_id,at)?!=*expected_case{return Err(ScheduleError::CaseChanged);}
        let exists:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM review_schedule WHERE id=?1 OR (case_id=?2 AND issue_id=?3))",
            params![id,case_id,issue_id],|r|r.get(0))?;
        if exists{return Err(ScheduleError::Duplicate);}
        let n:i64=tx.query_row("SELECT count(*) FROM review_schedule",[],|r|r.get(0))?;
        if n>=MAX_SCHEDULES{return Err(ScheduleError::Limit);}
        let d=Data{interval_days,due_at:first_due.max(at),status:Status::Ready,attempts:0,
            lease_until:None,claim_case:None,last_outcome:None,last_observed_at:None};
        tx.execute("INSERT INTO review_schedule(id,generation,revision,case_id,issue_id,payload)
            VALUES(?1,lower(hex(randomblob(16))),1,?2,?3,?4)",params![id,case_id,issue_id,serde_json::to_string(&d)?])?;
        let row=read(&tx,id)?;tx.commit()?;Ok(row.task())
    }
    pub fn get(&self,id:&str)->Result<Task,ScheduleError>{
        let tx=self.conn.unchecked_transaction()?;let r=read(&tx,id)?;tx.commit()?;Ok(r.task())
    }
    /// Due list is metadata only. Claim independently checks case and retention.
    pub fn due(&self)->Result<Vec<Task>,ScheduleError>{
        let tx=self.conn.unchecked_transaction()?;let at=time()?;
        let ids:Vec<String>={let mut q=tx.prepare("SELECT id FROM review_schedule ORDER BY id LIMIT 257")?;
            let rows=q.query_map([],|r|r.get(0))?;rows.collect::<Result<Vec<_>,_>>()?};
        if ids.len()>MAX_SCHEDULES as usize{return Err(ScheduleError::Limit);}
        let mut tasks=Vec::new();
        for id in ids{
            let r=read(&tx,&id)?;
            if r.data.status==Status::Ready&&r.data.due_at<=at{tasks.push(r.task());}
        }
        tasks.sort_by(|a,b|a.due_at.cmp(&b.due_at).then(a.id.cmp(&b.id)));
        tx.commit()?;Ok(tasks)
    }
    pub fn claim(&mut self,id:&str,expected:&Cursor)->Result<Task,ScheduleError>{
        let at=time()?;let tx=self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut r=read(&tx,id)?;check(&r,expected)?;
        if r.data.status!=Status::Ready{return Err(ScheduleError::InvalidTransition);}
        if at<r.data.due_at{return Err(ScheduleError::NotDue);}
        if r.data.last_observed_at.is_some_and(|t|at<t){return Err(ScheduleError::Clock);}
        r.data.claim_case=Some(case_cursor(&tx,&r.case_id,&r.issue_id,at)?);
        r.data.lease_until=Some(plus(at,LEASE_SECONDS)?);
        r.data.attempts+=1;r.data.status=Status::Claimed;
        save(&tx,&mut r)?;tx.commit()?;Ok(r.task())
    }
    /// A confirmed task observation is not a formal case review or a finding.
    /// Current case revision must equal the claim snapshot.
    pub fn finish(&mut self,id:&str,expected:&Cursor,outcome:Outcome,confirmed:bool)->Result<Task,ScheduleError>{
        if !confirmed||outcome==Outcome::LeaseAbandoned{return Err(ScheduleError::InvalidInput);}
        let at=time()?;let tx=self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut r=read(&tx,id)?;check(&r,expected)?;
        if r.data.status!=Status::Claimed{return Err(ScheduleError::InvalidTransition);}
        let lease=r.data.lease_until.ok_or(ScheduleError::InvalidSnapshot)?;
        if at>=lease{return Err(ScheduleError::LeaseExpired);}
        if at<lease.saturating_sub(LEASE_SECONDS){return Err(ScheduleError::Clock);}
        let cur=case_cursor(&tx,&r.case_id,&r.issue_id,at)?;
        if r.data.claim_case.as_ref()!=Some(&cur){return Err(ScheduleError::CaseChanged);}
        let d=&mut r.data;
        match outcome{
            Outcome::TemporaryFailure=>retry(d,at,outcome)?,
            Outcome::AccessBlocked=>{
                d.status=Status::Paused;d.lease_until=None;d.claim_case=None;
                d.last_outcome=Some(outcome);d.last_observed_at=Some(at);
            },
            Outcome::MaterialFound|Outcome::NoPublicResult=>{
                d.status=Status::Ready;d.attempts=0;d.lease_until=None;d.claim_case=None;
                d.last_outcome=Some(outcome);d.last_observed_at=Some(at);
                d.due_at=plus(at,u64::from(d.interval_days)*DAY)?;
            },
            Outcome::LeaseAbandoned=>return Err(ScheduleError::InvalidInput),
        }
        save(&tx,&mut r)?;tx.commit()?;Ok(r.task())
    }
    /// Explicitly recover an expired claim; never pretends that a search occurred.
    pub fn recover(&mut self,id:&str,expected:&Cursor)->Result<Task,ScheduleError>{
        let at=time()?;let tx=self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut r=read(&tx,id)?;check(&r,expected)?;
        if r.data.status!=Status::Claimed||r.data.lease_until.is_none_or(|t|at<t){
            return Err(ScheduleError::InvalidTransition);
        }
        retry(&mut r.data,at,Outcome::LeaseAbandoned)?;
        save(&tx,&mut r)?;tx.commit()?;Ok(r.task())
    }
    /// Pause invalidates any outstanding claim. No fabricated observation.
    pub fn pause(&mut self,id:&str,expected:&Cursor)->Result<Task,ScheduleError>{
        let tx=self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut r=read(&tx,id)?;check(&r,expected)?;
        if r.data.status==Status::Paused{return Err(ScheduleError::InvalidTransition);}
        r.data.status=Status::Paused;r.data.lease_until=None;r.data.claim_case=None;
        save(&tx,&mut r)?;tx.commit()?;Ok(r.task())
    }
    /// Explicitly reapprove a paused plan. AccessBlocked requires independent
    /// source authorization before the caller performs any future search.
    pub fn resume(&mut self,id:&str,expected:&Cursor,confirmed:bool)->Result<Task,ScheduleError>{
        if !confirmed{return Err(ScheduleError::InvalidInput);}
        let at=time()?;let tx=self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut r=read(&tx,id)?;check(&r,expected)?;
        if r.data.status!=Status::Paused{return Err(ScheduleError::InvalidTransition);}
        if r.data.last_observed_at.is_some_and(|t|at<t){return Err(ScheduleError::Clock);}
        case_cursor(&tx,&r.case_id,&r.issue_id,at)?;
        r.data.status=Status::Ready;r.data.attempts=0;r.data.due_at=at;
        save(&tx,&mut r)?;tx.commit()?;Ok(r.task())
    }
    pub fn delete(&mut self,id:&str,expected:&Cursor)->Result<(),ScheduleError>{
        let tx=self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let r=read(&tx,id)?;check(&r,expected)?;
        tx.execute("DELETE FROM review_schedule WHERE id=?1",[id])?;
        tx.commit()?;Ok(())
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn bounded_retry_and_expiry_never_fabricate_a_search(){
        let mut d=Data{interval_days:30,due_at:1,status:Status::Claimed,attempts:1,
            lease_until:Some(1000),claim_case:Some(Cursor{generation:"a".repeat(32),revision:1}),
            last_outcome:None,last_observed_at:None};
        retry(&mut d,1000,Outcome::LeaseAbandoned).unwrap();
        assert_eq!(d.status,Status::Ready);assert_eq!(d.due_at,4600);assert_eq!(d.last_outcome,Some(Outcome::LeaseAbandoned));
        d.attempts=2;retry(&mut d,5000,Outcome::TemporaryFailure).unwrap();assert_eq!(d.due_at,12200);
        d.attempts=3;retry(&mut d,13000,Outcome::TemporaryFailure).unwrap();assert_eq!(d.status,Status::Paused);
    }
}
