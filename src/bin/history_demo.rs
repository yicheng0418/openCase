use opencase_core::{adapter::{Fixture,OfflineSource,Session,SourceMode,Availability},history::{self,Plan,Marker,Role,DAY},content::IssueKind,legal_guard::Access};
use std::time::Duration;
fn main(){
    let mut s=Session::new(6).unwrap();
    let start=1_700_000_000;
    let t1=start+DAY;let t2=start+40*DAY;
    let fixtures=vec![Fixture::new("a","synthetic:promise-a","g1",t1,&["repair"]).unwrap(),
        Fixture::new("b","synthetic:promise-b","g1",t1,&["repair"]).unwrap(),
        Fixture::new("c","synthetic:completion-b","g2",t2,&["repair"]).unwrap()];
    s.register(OfflineSource::new("archive",SourceMode::NoticeIndex,Access::Confirmed,Availability::Ready,Duration::ZERO,fixtures).unwrap()).unwrap();
    s.register(OfflineSource::new("other",SourceMode::SearchIndex,Access::Confirmed,Availability::Unavailable,Duration::ZERO,vec![]).unwrap()).unwrap();
    let markers=vec![Marker::new("synthetic:promise-a","event-a","repair",IssueKind::Rectification,Role::Promise,t1,Some(start)).unwrap(),
        Marker::new("synthetic:promise-b","event-b","repair",IssueKind::Rectification,Role::Promise,t1,Some(start)).unwrap(),
        Marker::new("synthetic:completion-b","event-b","repair",IssueKind::Rectification,Role::CompletionClaim,t2,Some(start)).unwrap()];
    let p=Plan::new(start,start+90*DAY-1,30*DAY,&["archive","other"],&["repair"],8,30*DAY).unwrap();
    println!("{}",serde_json::to_string(&history::scan(&mut s,&p,&markers).unwrap()).unwrap());
}
