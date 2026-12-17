//! Phase 2C: explicit, expiring approval for fixed HTTPS endpoints.
//! Default build cannot make HTTP requests. No real sources are pre-approved.
//! Declarations are product gates, not legal findings. Responses are untrusted.
use crate::legal_guard::{Access, Finding, Purpose};
use serde::Serialize;
use std::{collections::BTreeMap, net::Ipv4Addr, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};
use url::{Host, Url};

pub const MAX_BODY: usize = 512 * 1024;
pub const MAX_APPROVAL_SECONDS: u64 = 30 * 86400;
const MAX_SOURCES: usize = 32;
const MAX_REQUESTS: u32 = 100;
const MIN_COOLDOWN: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Media { Json, Xml, Html, Text }
impl Media {
    fn matches(self, content_type: &str) -> bool {
        let mime = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        match self {
            Self::Json => mime == "application/json" || mime == "application/feed+json",
            Self::Xml => matches!(mime.as_str(), "application/xml" | "text/xml" | "application/rss+xml" | "application/atom+xml"),
            Self::Html => mime == "text/html",
            Self::Text => mime == "text/plain",
        }
    }
}
#[derive(Debug, Clone)]
pub struct Approval {
    pub access: Access,
    pub purpose: Purpose,
    pub terms: Finding,
    pub automated_access: Finding,
    pub copyright: Finding,
    pub necessity: Finding,
    pub privacy_plan: Finding,
    pub network_review: Finding,
    pub reviewed_at: u64,
    pub expires_at: u64,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GatewayError {
    InvalidId, InvalidEndpoint, NonPublicAddress, IncompleteApproval, InvalidApprovalWindow,
    InvalidLimit, DuplicateSource, TooManySources, UnknownSource, Clock,
}
#[derive(Debug, Clone)]
pub struct Source {
    id: String,
    endpoint: Url,
    pinned_ipv4: Ipv4Addr,
    media: Media,
    max_bytes: usize,
    cooldown: Duration,
    approval: Approval,
}
fn valid_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 &&
        s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b,b'-'|b'_'))
}
fn parse_endpoint(s: &str) -> Result<Url, GatewayError> {
    // Canonical fixed URLs only: no embedded credentials, query, fragment, custom port,
    // encoded path, dot traversal, backslashes, IP literals or single-label names.
    if s.len() > 1024 || !s.starts_with("https://") || s.bytes().any(|b| b.is_ascii_control() || b == b' ' || b == b'\\' || b == b'%') {
        return Err(GatewayError::InvalidEndpoint);
    }
    let u = Url::parse(s).map_err(|_| GatewayError::InvalidEndpoint)?;
    let host = match u.host() {
        Some(Host::Domain(h)) => h,
        _ => return Err(GatewayError::InvalidEndpoint),
    };
    if u.scheme() != "https" || !u.username().is_empty() || u.password().is_some()
        || u.port().is_some() || u.query().is_some() || u.fragment().is_some()
        || !host.contains('.') || host.ends_with('.') || host.ends_with(".local")
        || host.ends_with(".localhost") || host.ends_with(".internal") || host.ends_with(".onion")
        || host.ends_with(".test") || host.ends_with(".invalid")
        || host.ends_with(".example") || u.as_str() != s
        || u.path().contains("//") {
        return Err(GatewayError::InvalidEndpoint);
    }
    // Limit path to static, unambiguous ASCII characters.
    if !u.path().bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b,b'/'|b'-'|b'_'|b'.')) {
        return Err(GatewayError::InvalidEndpoint);
    }
    Ok(u)
}
/// Conservative IPv4-only subset. Special-use ranges are excluded, including
/// the entire 192.0.0/24 and 192.88.99/24. Network-layer isolation remains necessary.
pub fn public_ipv4(ip: Ipv4Addr) -> bool {
    let [a,b,c,_] = ip.octets();
    !(a == 0 || a == 10 || a == 127 || a >= 224
      || (a == 100 && (64..=127).contains(&b))
      || (a == 169 && b == 254)
      || (a == 172 && (16..=31).contains(&b))
      || (a == 192 && (b == 168 || (b == 0 && (c == 0 || c == 2)) || (b == 88 && c == 99)))
      || (a == 198 && (b == 18 || b == 19 || (b == 51 && c == 100)))
      || (a == 203 && b == 0 && c == 113))
}
fn check_approval(a: &Approval) -> Result<(), GatewayError> {
    if a.access != Access::Confirmed || a.purpose != Purpose::PublicInterest
        || [a.terms,a.automated_access,a.copyright,a.necessity,a.privacy_plan,a.network_review]
            .iter().any(|v| *v != Finding::Confirmed) {
        return Err(GatewayError::IncompleteApproval);
    }
    if a.expires_at <= a.reviewed_at || a.expires_at - a.reviewed_at > MAX_APPROVAL_SECONDS {
        return Err(GatewayError::InvalidApprovalWindow);
    }
    Ok(())
}
impl Source {
    pub fn new(id: &str, endpoint: &str, pinned_ipv4: Ipv4Addr, media: Media,
        max_bytes: usize, cooldown: Duration, approval: Approval) -> Result<Self, GatewayError> {
        if !valid_id(id) { return Err(GatewayError::InvalidId); }
        let endpoint = parse_endpoint(endpoint)?;
        if !public_ipv4(pinned_ipv4) { return Err(GatewayError::NonPublicAddress); }
        if max_bytes == 0 || max_bytes > MAX_BODY || cooldown < MIN_COOLDOWN {
            return Err(GatewayError::InvalidLimit);
        }
        check_approval(&approval)?;
        Ok(Self { id:id.into(), endpoint, pinned_ipv4, media, max_bytes, cooldown, approval })
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Status {
    Disabled, ApprovalInactive, BudgetExhausted, Cooldown, TransportFailure,
    RedirectBlocked, AccessDenied, NotFound, RateLimited, ServerError,
    UnexpectedStatus, UnsupportedMedia, UnsupportedEncoding, TooLarge, EmptyBody, Retrieved,
}
#[derive(Debug, Serialize)]
pub struct Receipt {
    pub source_id: String,
    pub status: Status,
    pub http_status: Option<u16>,
    pub bytes: usize,
    pub remaining_attempts: u32,
}
/// No Serialize implementation for response bytes: no implicit AI export.
/// Caller must treat content as untrusted and process only after further review.
pub struct Fetch {
    pub receipt: Receipt,
    body: Option<Vec<u8>>,
}
impl Fetch {
    pub fn local_untrusted_body(&self) -> Option<&[u8]> { self.body.as_deref() }
}
struct Raw {
    status: u16,
    media: Option<String>,
    encoding: Option<String>,
    length: Option<u64>,
    body: Vec<u8>,
}
fn classify(s: &Source, r: Raw) -> (Status, usize, Option<Vec<u8>>) {
    let status = match r.status {
        200 => None,
        300..=399 => Some(Status::RedirectBlocked),
        401 | 403 | 451 => Some(Status::AccessDenied),
        404 | 410 => Some(Status::NotFound),
        429 => Some(Status::RateLimited),
        500..=599 => Some(Status::ServerError),
        _ => Some(Status::UnexpectedStatus),
    };
    if let Some(status) = status { return (status,0,None); }
    if r.encoding.as_deref().is_some_and(|v| !v.trim().eq_ignore_ascii_case("identity")) {
        return (Status::UnsupportedEncoding,0,None);
    }
    if !r.media.as_deref().is_some_and(|v| s.media.matches(v)) {
        return (Status::UnsupportedMedia,0,None);
    }
    if r.length.is_some_and(|v| v > s.max_bytes as u64) || r.body.len() > s.max_bytes {
        return (Status::TooLarge,0,None);
    }
    if r.body.is_empty() { return (Status::EmptyBody,0,None); }
    (Status::Retrieved,r.body.len(),Some(r.body))
}

pub struct Gateway {
    enabled: bool,
    remaining: u32,
    sources: BTreeMap<String, Source>,
    last_attempt: BTreeMap<String, Instant>,
}
impl Gateway {
    /// Even an explicitly enabled gateway has no source until approved and registered.
    pub fn new(enable_live: bool, budget: u32) -> Result<Self, GatewayError> {
        if budget == 0 || budget > MAX_REQUESTS { return Err(GatewayError::InvalidLimit); }
        Ok(Self { enabled:enable_live, remaining:budget, sources:BTreeMap::new(),last_attempt:BTreeMap::new() })
    }
    pub fn register(&mut self, s: Source) -> Result<(), GatewayError> {
        if self.sources.contains_key(&s.id) { return Err(GatewayError::DuplicateSource); }
        if self.sources.len() >= MAX_SOURCES { return Err(GatewayError::TooManySources); }
        self.sources.insert(s.id.clone(),s); Ok(())
    }
    /// Removing approval never clears cooldown history.
    pub fn revoke(&mut self, id: &str) -> bool { self.sources.remove(id).is_some() }
    pub fn fetch(&mut self,id: &str) -> Result<Fetch,GatewayError> {
        let now=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_|GatewayError::Clock)?.as_secs();
        self.run(id,now,cfg!(feature="network-preview"), transport)
    }
    fn run<F>(&mut self,id:&str,now:u64,compiled:bool,fetch:F)->Result<Fetch,GatewayError>
        where F: FnOnce(&Source)->Result<Raw,()> {
        let s=self.sources.get(id).ok_or(GatewayError::UnknownSource)?;
        let tick=Instant::now();
        let blocked=if !self.enabled || !compiled { Some(Status::Disabled) }
            else if now < s.approval.reviewed_at || now >= s.approval.expires_at { Some(Status::ApprovalInactive) }
            else if self.remaining == 0 { Some(Status::BudgetExhausted) }
            else if self.last_attempt.get(id).is_some_and(|v| tick.duration_since(*v)<s.cooldown) { Some(Status::Cooldown) }
            else { None };
        let (status,http_status,bytes,body)=if let Some(status)=blocked { (status,None,0,None) } else {
            self.remaining-=1;
            self.last_attempt.insert(id.into(),tick);
            match fetch(s) {
                Ok(r)=>{let code=r.status;let (status,n,body)=classify(s,r);(status,Some(code),n,body)},
                Err(())=>(Status::TransportFailure,None,0,None)
            }
        };
        Ok(Fetch { receipt:Receipt{source_id:id.into(),status,http_status,bytes,remaining_attempts:self.remaining},body })
    }
}
#[cfg(not(feature="network-preview"))]
fn transport(_: &Source)->Result<Raw,()> { Err(()) }

#[cfg(feature="network-preview")]
fn transport(s:&Source)->Result<Raw,()> {
    use reqwest::{blocking::Client, header::{CONTENT_TYPE,CONTENT_ENCODING,CONTENT_LENGTH}};
    use std::{io::Read,net::{SocketAddr,IpAddr}};
    let host=s.endpoint.host_str().ok_or(())?;
    // Resolve only the reviewed endpoint to the reviewed address. No redirect,
    // proxy, credentials, cookies, decompression features or caller headers.
    let client=Client::builder().https_only(true).no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5)).timeout(Duration::from_secs(15))
        .resolve(host,SocketAddr::new(IpAddr::V4(s.pinned_ipv4),443))
        .user_agent("OpenCase/0.1.5 (explicit-source-preview)")
        .build().map_err(|_|())?;
    let mut response=client.get(s.endpoint.clone()).send().map_err(|_|())?;
    let status=response.status().as_u16();
    let media=response.headers().get(CONTENT_TYPE).map(|v| v.to_str().map(str::to_owned)).transpose().map_err(|_|())?;
    let encoding=response.headers().get(CONTENT_ENCODING).map(|v| v.to_str().map(str::to_owned)).transpose().map_err(|_|())?;
    let length=response.headers().get(CONTENT_LENGTH).map(|v|v.to_str().ok().and_then(|v|v.parse::<u64>().ok()).ok_or(())).transpose()?;
    let mut body=Vec::new();
    // Never read error/redirect bodies or an unsupported media/encoding.
    if status==200 && media.as_deref().is_some_and(|v|s.media.matches(v))
        && encoding.as_deref().map_or(true,|v|v.trim().eq_ignore_ascii_case("identity"))
        && length.map_or(true,|v|v<=s.max_bytes as u64) {
        (&mut response).take(s.max_bytes as u64+1).read_to_end(&mut body).map_err(|_|())?;
    }
    Ok(Raw{status,media,encoding,length,body})
}

#[cfg(test)]
mod tests {
    use super::*;
    fn approved()->Approval {
        Approval{access:Access::Confirmed,purpose:Purpose::PublicInterest,terms:Finding::Confirmed,
        automated_access:Finding::Confirmed,copyright:Finding::Confirmed,necessity:Finding::Confirmed,
        privacy_plan:Finding::Confirmed,network_review:Finding::Confirmed,reviewed_at:100,expires_at:200}
    }
    fn source(id:&str)->Source {
        // Inert fixture; mock tests never use the actual transport.
        Source::new(id,"https://example.com/feed.xml",Ipv4Addr::new(93,184,216,34),Media::Xml,10,
            Duration::from_secs(30),approved()).unwrap()
    }
    fn raw(status:u16,body:&[u8])->Raw {
        Raw{status,media:Some("application/rss+xml".into()),encoding:None,length:None,body:body.to_vec()}
    }
    #[test]
    fn rejects_ambiguous_or_unapproved_endpoints(){
        for s in ["http://example.com/x","https://user@example.com/x","https://example.com/x?q=a",
        "https://example.com/x#p","https://example.com:8443/x","https://127.0.0.1/x",
        "https://example.com/a/../x","https://example.com/a%2fx","https://localhost/x",
        "https://example.com/a//b","https://host.internal/x"]{
            assert!(parse_endpoint(s).is_err(),"{s}");
        }
    }
    #[test]
    fn rejects_special_addresses(){
        for s in ["0.1.2.3","10.0.0.1","127.0.0.1","169.254.169.254","172.16.0.1",
        "192.168.1.1","100.64.0.1","192.0.2.1","198.51.100.1","203.0.113.1","224.0.0.1","255.255.255.255"]{
            assert!(!public_ipv4(s.parse().unwrap()),"{s}");
        }
    }
    #[test]
    fn incomplete_approval_rejected(){
        let mut a=approved();a.automated_access=Finding::Unknown;
        assert_eq!(check_approval(&a),Err(GatewayError::IncompleteApproval));
        let mut a=approved();a.expires_at=a.reviewed_at+MAX_APPROVAL_SECONDS+1;
        assert_eq!(check_approval(&a),Err(GatewayError::InvalidApprovalWindow));
    }
    #[test]
    fn disabled_gateway_never_calls_transport(){
        let mut g=Gateway::new(false,1).unwrap();g.register(source("a")).unwrap();
        let f=g.run("a",150,true,|_|panic!("must not call")).unwrap();
        assert_eq!(f.receipt.status,Status::Disabled);assert_eq!(f.receipt.remaining_attempts,1);
    }
    #[test]
    fn build_flag_and_expiry_are_separate(){
        let mut g=Gateway::new(true,1).unwrap();g.register(source("a")).unwrap();
        assert_eq!(g.run("a",150,false,|_|panic!()).unwrap().receipt.status,Status::Disabled);
        assert_eq!(g.run("a",200,true,|_|panic!()).unwrap().receipt.status,Status::ApprovalInactive);
    }
    #[test]
    fn retrieval_does_not_serialize_body(){
        let mut g=Gateway::new(true,2).unwrap();g.register(source("a")).unwrap();
        let f=g.run("a",150,true,|_|Ok(raw(200,b"<rss/>"))).unwrap();
        assert_eq!(f.receipt.status,Status::Retrieved);
        assert_eq!(f.local_untrusted_body(),Some(&b"<rss/>"[..]));
        assert!(!serde_json::to_string(&f.receipt).unwrap().contains("<rss/>"));
        assert_eq!(g.run("a",150,true,|_|panic!()).unwrap().receipt.status,Status::Cooldown);
    }
    #[test]
    fn status_never_implies_no_public_result(){
        for (code,status) in [(302,Status::RedirectBlocked),(403,Status::AccessDenied),
            (404,Status::NotFound),(429,Status::RateLimited),(503,Status::ServerError),(204,Status::UnexpectedStatus)]{
            assert_eq!(classify(&source("a"),raw(code,b"x")).0,status);
        }
        assert_eq!(classify(&source("a"),raw(200,b"")).0,Status::EmptyBody);
    }
    #[test]
    fn media_encoding_and_size_limits(){
        let s=source("a");let mut r=raw(200,b"x");r.media=Some("image/png".into());
        assert_eq!(classify(&s,r).0,Status::UnsupportedMedia);
        let mut r=raw(200,b"x");r.encoding=Some("gzip".into());
        assert_eq!(classify(&s,r).0,Status::UnsupportedEncoding);
        assert_eq!(classify(&s,raw(200,b"12345678901")).0,Status::TooLarge);
        let mut r=raw(200,b"x");r.length=Some(11);
        assert_eq!(classify(&s,r).0,Status::TooLarge);
    }
    #[test]
    fn failure_consumes_budget_and_revocation_blocks(){
        let mut g=Gateway::new(true,1).unwrap();g.register(source("a")).unwrap();g.register(source("b")).unwrap();
        assert_eq!(g.run("a",150,true,|_|Err(())).unwrap().receipt.status,Status::TransportFailure);
        assert_eq!(g.run("b",150,true,|_|panic!()).unwrap().receipt.status,Status::BudgetExhausted);
        assert!(g.revoke("a"));
        assert!(matches!(g.run("a",150,true,|_|panic!()),Err(GatewayError::UnknownSource)));
    }
}
