use opencase_core::{content::*, storage::Store, Axis, State};
fn rss(body:&str)->String { format!("<rss version=\"2.0\"><channel>{body}</channel></rss>") }
fn item(title:&str,body:&str)->String {format!("<item><title>{title}</title><description>{body}</description></item>")}
#[test]
fn rss_notice_yields_candidate_not_verified_fact(){
    let input=rss(&item("合成公告","已成立调查组，将适时公布调查结果。将完成整改。"));
    let batch=parse("fixture",Format::Rss,input.as_bytes()).unwrap();
    assert_eq!(batch.len(),1);
    assert_eq!(batch.title(0),Some("合成公告"));
    let c=discover(&batch);
    assert_eq!(c.len(),2);
    assert_eq!(c[0].kind(),IssueKind::InvestigationResult);
    assert_eq!(c[0].reference(),"synthetic:fixture-0");
}
#[test]
fn atom_uses_correct_namespace_and_plain_text(){
    let xml=r#"<feed xmlns="http://www.w3.org/2005/Atom"><entry><title type="text">合成公告</title><summary>将启动召回。</summary></entry></feed>"#;
    assert_eq!(discover(&parse("fixture",Format::Atom,xml.as_bytes()).unwrap())[0].kind(),IssueKind::Recall);
    let wrong=xml.replace("http://www.w3.org/2005/Atom","urn:wrong");
    assert!(matches!(parse("fixture",Format::Atom,wrong.as_bytes()),Err(ContentError::WrongFormat)));
    let html=xml.replace("type=\"text\"","type=\"html\"");
    assert!(matches!(parse("fixture",Format::Atom,html.as_bytes()),Err(ContentError::UnsupportedMarkup)));
}
#[test]
fn json_notice_is_versioned_and_strict(){
    let input=r#"{"version":1,"notices":[{"id":"N1","title":"合成通知","statement":"将依法赔偿。将组织验收。"}]}"#;
    let b=parse("fixture",Format::NoticeJson,input.as_bytes()).unwrap();
    let c=discover(&b);
    assert_eq!(c.len(),2);
    assert_eq!(c[0].reference(),"synthetic:fixture-N1");
    assert!(matches!(parse("fixture",Format::NoticeJson,input.replace("\"version\":1","\"version\":2").as_bytes()),Err(ContentError::WrongFormat)));
    assert!(parse("fixture",Format::NoticeJson,input.replace("\"id\":","\"unknown\":0,\"id\":").as_bytes()).is_err());
}
#[test]
fn declarations_and_processing_instructions_are_rejected(){
    for xml in [
        "<!DOCTYPE rss []><rss version=\"2.0\"><channel/></rss>",
        "<!DOCTYPE rss [<!ENTITY x SYSTEM 'file:///etc/passwd'>]><rss version=\"2.0\"><channel>&x;</channel></rss>",
        "<?instruction fetch?><rss version=\"2.0\"><channel/></rss>"
    ]{
        assert!(matches!(parse("fixture",Format::Rss,xml.as_bytes()),Err(ContentError::ForbiddenXml)));
    }
}
#[test]
fn nested_escaped_and_cdata_html_are_rejected(){
    for body in ["<script>bad</script>","&lt;b&gt;bad&lt;/b&gt;","<![CDATA[<img src='x'>]]>"] {
        assert!(matches!(parse("fixture",Format::Rss,rss(&item("fixture",body)).as_bytes()),Err(ContentError::UnsupportedMarkup)));
    }
}
#[test]
fn input_depth_nodes_and_field_limits(){
    assert!(matches!(parse("fixture",Format::Rss,&vec![b'a';MAX_INPUT+1]),Err(ContentError::TooLarge)));
    let deep=rss(&format!("{}{}", "<x>".repeat(MAX_DEPTH+1),"</x>".repeat(MAX_DEPTH+1)));
    assert!(matches!(parse("fixture",Format::Rss,deep.as_bytes()),Err(ContentError::TooDeep)));
    let nodes=rss(&"<x/>".repeat(MAX_NODES as usize+1));
    assert!(matches!(parse("fixture",Format::Rss,nodes.as_bytes()),Err(ContentError::InvalidXml)));
    let long=rss(&item(&"a".repeat(MAX_TITLE+1),"body"));
    assert!(matches!(parse("fixture",Format::Rss,long.as_bytes()),Err(ContentError::FieldTooLong)));
}
#[test]
fn missing_duplicate_fields_and_invalid_utf8_fail_closed(){
    let missing=rss("<item><title>fixture</title></item>");
    assert!(matches!(parse("fixture",Format::Rss,missing.as_bytes()),Err(ContentError::MissingField)));
    let dup=rss("<item><title>a</title><title>b</title><description>c</description></item>");
    assert!(matches!(parse("fixture",Format::Rss,dup.as_bytes()),Err(ContentError::DuplicateField)));
    assert!(matches!(parse("fixture",Format::Rss,&[255]),Err(ContentError::InvalidUtf8)));
}
#[test]
fn empty_batch_is_not_a_finding_and_duplicate_items_are_blocked(){
    let b=parse("fixture",Format::Rss,rss("").as_bytes()).unwrap();
    assert!(b.is_empty());assert!(discover(&b).is_empty());
    let dup=rss(&item("a","b").repeat(2));
    assert!(matches!(parse("fixture",Format::Rss,dup.as_bytes()),Err(ContentError::DuplicateItem)));
    let many=rss(&(0..=MAX_ITEMS).map(|i|item(&format!("item{i}"),"body")).collect::<String>());
    assert!(matches!(parse("fixture",Format::Rss,many.as_bytes()),Err(ContentError::TooManyItems)));
}
#[test]
fn historical_completed_negated_and_speculative_statements_not_promoted(){
    let body="已公布调查结果。不会将公布调查结果。如果将完成整改。网传将启动召回。曾承诺将依法赔偿。原计划将组织验收。";
    let b=parse("fixture",Format::Rss,rss(&item("fixture",body)).as_bytes()).unwrap();
    assert!(discover(&b).is_empty());
}
#[test]
fn repeated_phrase_deduplicates_per_material_and_packet_omits_body(){
    let body="将完成整改。将完成整改。内部合成测试标记。";
    let b=parse("fixture",Format::Rss,rss(&item("fixture",body)).as_bytes()).unwrap();
    let c=discover(&b);
    assert_eq!(c.len(),1);
    assert!(!serde_json::to_string(&c).unwrap().contains("内部合成测试标记"));
}
#[test]
fn explicit_confirmation_creates_unknown_issue_only(){
    let b=parse("fixture",Format::Rss,rss(&item("fixture","将完成整改。")).as_bytes()).unwrap();
    let c=discover(&b);
    assert!(matches!(c[0].propose("I",false),Err(ContentError::ConfirmationRequired)));
    let mut s=Store::open(":memory:").unwrap();
    s.create("C","Synthetic case").unwrap();
    let v=s.apply("C",1,c[0].propose("I",true).unwrap()).unwrap();
    assert_eq!(v.case.issues().next().unwrap().state(),State::Unknown);
    assert_eq!(v.case.progress(Axis::Disposition).percent(),Some(0.0));
    assert_eq!(v.case.progress(Axis::Fact).percent(),None);
}
