//! Phase 2D: constrained synthetic RSS/Atom/notice parsing and candidate extraction.
//! No network, HTML rendering, automatic evidence admission, or case status changes.
use crate::{storage::Command, Axis, Issue};
use roxmltree::{Document, Node, ParsingOptions};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use sha2::{Digest, Sha256};

pub const MAX_INPUT: usize = 128 * 1024;
pub const MAX_NODES: u32 = 4096;
pub const MAX_DEPTH: usize = 24;
pub const MAX_ITEMS: usize = 64;
pub const MAX_TITLE: usize = 512;
pub const MAX_TEXT: usize = 8192;
const ATOM: &str = "http://www.w3.org/2005/Atom";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Format { Rss, Atom, NoticeJson }

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContentError {
    InvalidFixtureId, TooLarge, InvalidUtf8, ForbiddenXml, InvalidXml, TooDeep,
    WrongFormat, MissingField, DuplicateField, UnsupportedMarkup, InvalidText,
    FieldTooLong, TooManyItems, DuplicateItem, InvalidJson, ConfirmationRequired,
    InvalidIssue,
}
fn token(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 &&
        s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b,b'-'|b'_'))
}
fn text(s: &str, cap: usize) -> Result<String, ContentError> {
    let s = s.trim();
    if s.is_empty() || s.chars().any(|c| c.is_control() && !matches!(c,'\n'|'\r'|'\t')) {
        return Err(ContentError::InvalidText);
    }
    if s.len() > cap { return Err(ContentError::FieldTooLong); }
    // Conservative plain-text subset: even escaped or CDATA HTML is rejected.
    if s.contains('<') || s.contains('>') { return Err(ContentError::UnsupportedMarkup); }
    Ok(s.to_owned())
}

#[derive(Debug)]
struct Material {
    reference: String,
    title: String,
    statement: String,
}
/// Fingerprint of normalized title and statement, not raw document bytes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Anchor {
    reference: String,
    digest: String,
}
impl Anchor {
    pub fn reference(&self) -> &str { &self.reference }
    pub fn digest(&self) -> &str { &self.digest }
}
fn anchor(m: &Material) -> Anchor {
    let mut h = Sha256::new();
    h.update(b"opencase-normalized-material-v1\0");
    for field in [&m.title, &m.statement] {
        h.update((field.len() as u64).to_be_bytes());
        h.update(field.as_bytes());
    }
    Anchor { reference: m.reference.clone(), digest: format!("{:x}", h.finalize()) }
}
/// Local-only batch, intentionally not Serialize. Full normalized text is not
/// emitted as an AI context packet. Fixture identity is caller-declared.
#[derive(Debug)]
pub struct Batch {
    format: Format,
    fixture: String,
    materials: Vec<Material>,
}
impl Batch {
    pub fn len(&self) -> usize { self.materials.len() }
    pub fn is_empty(&self) -> bool { self.materials.is_empty() }
    pub fn format(&self) -> Format { self.format }
    pub fn fixture(&self) -> &str { &self.fixture }
    pub fn anchors(&self) -> Vec<Anchor> { self.materials.iter().map(anchor).collect() }
    /// Local synthetic material only. Not exposed to an external model by default.
    pub(crate) fn semantic_material(&self, index: usize) -> Option<(Anchor, &str, &str)> {
        self.materials.get(index).map(|m| (anchor(m),m.title.as_str(),m.statement.as_str()))
    }
    pub fn title(&self, index: usize) -> Option<&str> {
        self.materials.get(index).map(|m| m.title.as_str())
    }
}
fn named(n: Node<'_, '_>, name: &str, namespace: Option<&str>) -> bool {
    n.is_element() && n.tag_name().name() == name && n.tag_name().namespace() == namespace
}
fn one<'a,'input>(n: Node<'a,'input>, name: &str, ns: Option<&str>)
    -> Result<Node<'a,'input>, ContentError> {
    let mut matches = n.children().filter(|c| named(*c,name,ns));
    let first = matches.next().ok_or(ContentError::MissingField)?;
    if matches.next().is_some() { return Err(ContentError::DuplicateField); }
    Ok(first)
}
fn field(n: Node<'_, '_>, cap: usize) -> Result<String, ContentError> {
    if n.children().any(|c| c.is_element() || c.is_pi()) {
        return Err(ContentError::UnsupportedMarkup);
    }
    // Join adjacent text/CDATA nodes without inserting artificial words.
    let mut s=String::new();
    for child in n.children().filter(|c| c.is_text()) {
        s.push_str(child.text().unwrap_or(""));
        if s.len()>cap { return Err(ContentError::FieldTooLong); }
    }
    text(&s,cap)
}
fn xml<'a>(input: &'a str, format: Format, fixture: &str) -> Result<Vec<Material>,ContentError> {
    // Reject declarations even when an empty DTD would otherwise parse.
    if input.contains("<!DOCTYPE") || input.contains("<!ENTITY") {
        return Err(ContentError::ForbiddenXml);
    }
    let doc=Document::parse_with_options(input,ParsingOptions{allow_dtd:false,nodes_limit:MAX_NODES})
        .map_err(|_|ContentError::InvalidXml)?;
    // XML parser itself bounds nodes. A post-parse depth check bounds further processing.
    for n in doc.descendants() {
        if n.ancestors().count()>MAX_DEPTH { return Err(ContentError::TooDeep); }
        if n.is_pi() { return Err(ContentError::ForbiddenXml); }
    }
    let root=doc.root_element();
    let (container, item, ns, body) = match format {
        Format::Rss if named(root,"rss",None) && root.attribute("version")==Some("2.0") =>
            (one(root,"channel",None)?,"item",None,"description"),
        Format::Atom if named(root,"feed",Some(ATOM)) =>
            (root,"entry",Some(ATOM),"summary"),
        _=>return Err(ContentError::WrongFormat),
    };
    let entries:Vec<_>=container.children().filter(|n|named(*n,item,ns)).collect();
    if entries.len()>MAX_ITEMS { return Err(ContentError::TooManyItems); }
    let mut materials=Vec::new();
    let mut keys=BTreeSet::new();
    for (i,e) in entries.into_iter().enumerate() {
        let title_node=one(e,"title",ns)?;
        let body_node=one(e,body,ns)?;
        // Atom only accepts plain-text constructs; HTML/XHTML and src references are rejected.
        if format==Format::Atom && [title_node,body_node].iter().any(|n|
            n.attribute("type").is_some_and(|v|v!="text") || n.attribute("src").is_some()) {
            return Err(ContentError::UnsupportedMarkup);
        }
        let title=field(title_node,MAX_TITLE)?;
        let statement=field(body_node,MAX_TEXT)?;
        if !keys.insert((title.clone(),statement.clone())) { return Err(ContentError::DuplicateItem); }
        materials.push(Material{reference:format!("synthetic:{fixture}-{i}"),title,statement});
    }
    Ok(materials)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoticeFile { version:u32, notices:Vec<Notice> }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Notice { id:String, title:String, statement:String }

/// Restricted parser for synthetic local fixtures. No gateway integration yet.
/// All invalid batches fail closed rather than silently dropping selected entries.
pub fn parse(fixture:&str,format:Format,bytes:&[u8])->Result<Batch,ContentError>{
    if !token(fixture) { return Err(ContentError::InvalidFixtureId); }
    if bytes.len()>MAX_INPUT { return Err(ContentError::TooLarge); }
    let input=std::str::from_utf8(bytes).map_err(|_|ContentError::InvalidUtf8)?;
    let materials=match format {
        Format::Rss|Format::Atom=>xml(input,format,fixture)?,
        Format::NoticeJson=>{
            let file:NoticeFile=serde_json::from_str(input).map_err(|_|ContentError::InvalidJson)?;
            if file.version!=1 { return Err(ContentError::WrongFormat); }
            if file.notices.len()>MAX_ITEMS { return Err(ContentError::TooManyItems); }
            let mut ids=BTreeSet::new();
            let mut out=Vec::new();
            for n in file.notices {
                if !token(&n.id) || n.id.len()>24 { return Err(ContentError::InvalidFixtureId); }
                if !ids.insert(n.id.clone()) { return Err(ContentError::DuplicateItem); }
                out.push(Material{reference:format!("synthetic:{fixture}-{}",n.id),
                    title:text(&n.title,MAX_TITLE)?,statement:text(&n.statement,MAX_TEXT)?});
            }
            out
        }
    };
    Ok(Batch{format,fixture:fixture.into(),materials})
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum IssueKind { InvestigationResult, Rectification, Compensation, Recall, Acceptance }
impl IssueKind {
    pub(crate) fn key(self) -> &'static str { match self {
        Self::InvestigationResult => "investigation", Self::Rectification => "rectification",
        Self::Compensation => "compensation", Self::Recall => "recall", Self::Acceptance => "acceptance",
    } }
}

struct Rule { kind:IssueKind, phrases:&'static [&'static str], question:&'static str, criterion:&'static str }
const RULES:&[Rule]=&[
    Rule{kind:IssueKind::InvestigationResult,phrases:&["将公布调查结果","将适时公布调查结果","调查结束后公布结果"],
        question:"是否已公布相应调查结果？",criterion:"找到与该事件范围相符的调查结果材料，并独立核实其来源与时效。"},
    Rule{kind:IssueKind::Rectification,phrases:&["将完成整改","将限期整改","责令限期整改"],
        question:"相关整改是否实际完成？",criterion:"核实整改范围及完成材料，不能仅以整改计划代替完成证据。"},
    Rule{kind:IssueKind::Compensation,phrases:&["将落实赔偿","将依法赔偿","将启动赔付"],
        question:"有关赔偿或赔付是否实际落实？",criterion:"核实适用范围及实际履行证据，不以承诺代替履行。"},
    Rule{kind:IssueKind::Recall,phrases:&["将实施召回","将启动召回"],
        question:"相关召回是否实际实施？",criterion:"核实召回范围、实施及公开进展材料。"},
    Rule{kind:IssueKind::Acceptance,phrases:&["将组织验收","整改后进行验收"],
        question:"相关项目是否完成验收？",criterion:"核实与本事件对应的验收结果及范围。"},
];
#[derive(Debug, Clone, Serialize)]
pub struct Candidate {
    kind:IssueKind,
    reference:String,
    anchor:Anchor,
    rule_version:u32,
    // Only the matched fixed phrase, not surrounding full text.
    matched_phrase:String,
    question:String,
    criterion:String,
    requires_review:bool,
}
impl Candidate {
    pub fn kind(&self)->IssueKind { self.kind }
    pub fn reference(&self)->&str { &self.reference }
    pub fn question(&self)->&str { &self.question }
    pub fn anchor(&self)->&Anchor { &self.anchor }
    /// A semantic suggestion uses the same fixed question/criterion templates as
    /// deterministic discovery. Model free text is never written into an issue.
    pub(crate) fn semantic(kind:IssueKind, anchor:Anchor)->Self {
        let rule=RULES.iter().find(|r|r.kind==kind).expect("all issue kinds have a template");
        Self{kind,reference:anchor.reference.clone(),anchor,rule_version:2,
            matched_phrase:"semantic-review-required".into(),question:rule.question.into(),
            criterion:rule.criterion.into(),requires_review:true}
    }
    /// Explicit human confirmation is required at the workflow boundary.
    /// A confirmed candidate creates an Unknown issue, not accepted evidence.
    pub fn propose(&self,issue_id:&str,confirmed:bool)->Result<Command,ContentError>{
        if !confirmed { return Err(ContentError::ConfirmationRequired); }
        if !token(issue_id) { return Err(ContentError::InvalidIssue); }
        let axis=if self.kind==IssueKind::InvestigationResult { Axis::Fact } else { Axis::Disposition };
        let i=Issue::new(issue_id,&self.question,&self.criterion,axis,1,1)
            .map_err(|_|ContentError::InvalidIssue)?;
        Ok(Command::AddIssue(i))
    }
}
/// Deliberately narrow rule-based suggestion. Neither a classifier of all
/// unresolved events nor a conclusion that a promise remains unfulfilled.
pub fn discover(batch:&Batch)->Vec<Candidate>{
    let mut out=Vec::new();
    for m in &batch.materials {
        let mut seen=BTreeSet::new();
        for sentence in m.statement.split(['。','！','？','；','\n','\r']) {
            // Conservative suppression of ambiguous/negated/reported phrases.
            if ["不","未","否认","如果","假设","传言","网传","谣言","据称","有人称",
                "已公布","已完成","已落实","已实施","已验收","已启动","原计划","曾承诺",
                "“","”","「","」","\"","'"].iter().any(|p|sentence.contains(p)) { continue; }
            for rule in RULES {
                if seen.contains(&rule.kind) { continue; }
                if let Some(phrase)=rule.phrases.iter().find(|p|sentence.contains(**p)) {
                    seen.insert(rule.kind);
                    out.push(Candidate{kind:rule.kind,reference:m.reference.clone(),anchor:anchor(m),rule_version:1,
                        matched_phrase:(*phrase).into(),question:rule.question.into(),
                        criterion:rule.criterion.into(),requires_review:true});
                }
            }
        }
    }
    out
}
