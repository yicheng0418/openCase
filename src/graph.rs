//! Phase 4A: current issue graph, conservative grouping, read-only export.
//! Source identity is declared; group count is not proof of independence.
use crate::{Case,Evidence,EvidenceStatus,Direction,State,context::Cursor,storage::StoreError};
use serde::Serialize;
use std::collections::{BTreeMap,BTreeSet};

pub const VERSION:u32=1;
pub const MAX_EDGES:usize=128;
pub const MAX_BYTES:usize=65536;
#[derive(Debug)]
pub enum GraphError{Store(StoreError),StaleCursor,UnknownIssue,InvalidIdentifier,TooLarge}
impl From<StoreError> for GraphError{fn from(e:StoreError)->Self{Self::Store(e)}}

fn root(parent:&mut [usize],mut i:usize)->usize{
    while parent[i]!=i {let p=parent[i];parent[i]=parent[p];i=parent[i];}i
}
/// Union on equal reference OR equal declared group, including transitive overlaps.
/// Applied to the selected basis; does not infer independence of remaining groups.
pub(crate) fn group_count<'a>(rows:impl IntoIterator<Item=&'a Evidence>)->usize{
    let mut parent=Vec::new();let mut refs=BTreeMap::new();let mut groups=BTreeMap::new();
    for e in rows{
        let i=parent.len();parent.push(i);
        for previous in [refs.insert(e.source_ref.as_str(),i),groups.insert(e.origin_group.as_str(),i)].into_iter().flatten(){
            let a=root(&mut parent,i);let b=root(&mut parent,previous);parent[a]=b;
        }
    }
    (0..parent.len()).map(|i|root(&mut parent,i)).collect::<BTreeSet<_>>().len()
}
fn token(s:&str)->bool{
    !s.is_empty()&&s.len()<=96&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_'|b'.'))
}
#[derive(Debug,Serialize)]
pub struct Edge{
    evidence_id:String,reference:String,declared_origin:String,
    direction:Direction,status:EvidenceStatus,in_basis:bool,
}
#[derive(Debug,Serialize)]
pub struct Packet{
    version:u32,cursor:Cursor,issue_id:String,state:State,min_origins:usize,
    edges:Vec<Edge>,basis_groups:usize,
}
pub(crate) fn build(c:&Case,issue_id:&str,cursor:Cursor)->Result<Packet,GraphError>{
    let i=c.issues.get(issue_id).ok_or(GraphError::UnknownIssue)?;
    if !token(issue_id){return Err(GraphError::InvalidIdentifier);}
    let mut edges=Vec::new();
    for k in &i.linked{
        let e=c.evidence.get(k).ok_or(GraphError::Store(StoreError::InvalidSnapshot))?;
        if e.status==EvidenceStatus::Withdrawn{continue;}
        if edges.len()>=MAX_EDGES{return Err(GraphError::TooLarge);}
        if !token(&e.id)||!token(&e.origin_group)||!e.source_ref.strip_prefix("synthetic:").is_some_and(token){
            return Err(GraphError::InvalidIdentifier);
        }
        edges.push(Edge{evidence_id:e.id.clone(),reference:e.source_ref.clone(),
            declared_origin:e.origin_group.clone(),direction:e.direction,status:e.status,in_basis:i.accepted_basis.contains(k)});
    }
    let p=Packet{version:VERSION,cursor,issue_id:issue_id.into(),state:i.state,min_origins:i.min_origins,
        edges,basis_groups:group_count(i.accepted_basis.iter().map(|k|&c.evidence[k]))};
    if serde_json::to_vec(&p).map_err(StoreError::from)?.len()>MAX_BYTES{return Err(GraphError::TooLarge);}
    Ok(p)
}
