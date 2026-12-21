//! Phase 4B: reviewed challenge submissions. No model authority or automated
//! search. Review observations are distinct from a human decision to reassess.
use crate::{context::Cursor,storage::{Store,StoreError,Command,VersionedCase},Review,SearchOutcome};

#[derive(Debug)]
pub enum ChallengeError { ConfirmationRequired, InvalidReview, Store(StoreError) }
impl From<StoreError> for ChallengeError { fn from(e:StoreError)->Self{Self::Store(e)} }

#[derive(Debug)]
pub enum Decision {
    RecordSearch,
    /// A human has reviewed new material and independently requests reassessment.
    /// This is neither an acceptance of the new material nor a finding of wrongdoing.
    Reassess { reason:String },
}

fn valid_text(s:&str,max:usize)->bool{
    !s.trim().is_empty()&&s.len()<=max&&!s.chars().any(|c|c.is_control())
}
fn date(s:&str)->bool{
    let b=s.as_bytes();
    if b.len()!=10||b[4]!=b'-'||b[7]!=b'-'||
        !b.iter().enumerate().all(|(i,v)|i==4||i==7||v.is_ascii_digit()){return false;}
    let y=s[0..4].parse::<u32>().unwrap_or(0);
    let m=s[5..7].parse::<u32>().unwrap_or(0);
    let d=s[8..10].parse::<u32>().unwrap_or(0);
    let leap=y%4==0&&(y%100!=0||y%400==0);
    let max=match m{1|3|5|7|8|10|12=>31,4|6|9|11=>30,2 if leap=>29,2=>28,_=>0};
    y>0&&d>0&&d<=max
}

/// An explicit local reviewer action; bool is not identity authentication.
/// Reassessment is atomic with the review record; stale results cannot write.
pub fn submit(store:&mut Store,case_id:&str,expected:&Cursor,review:Review,
    decision:Decision,confirmed:bool)->Result<VersionedCase,ChallengeError>{
    if !confirmed{return Err(ChallengeError::ConfirmationRequired);}
    if !valid_text(&review.issue_id,96)||!valid_text(&review.scope,512)||!date(&review.date){
        return Err(ChallengeError::InvalidReview);
    }
    let command=match decision {
        Decision::RecordSearch=>Command::Review(review),
        Decision::Reassess{reason}=>{
            if review.outcome!=SearchOutcome::MaterialFound||!valid_text(&reason,512){
                return Err(ChallengeError::InvalidReview);
            }
            Command::Reassess{review,note:reason}
        }
    };
    Ok(store.apply_checked(case_id,expected,command)?)
}
