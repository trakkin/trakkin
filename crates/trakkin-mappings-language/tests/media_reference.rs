use trakkin_mappings_language::{MAXIMUM_NATIVE_REF_BYTES, parse};

#[test]
fn quoted_references_survive_editing_without_reinterpreting_mapping_syntax() {
    let opaque = " a,b [c] <d> \"quoted\" \\ # @ ";
    let value = format!("a.example://{opaque}");
    let source = format!("{} => b://1", serde_json::to_string(&value).unwrap());
    let canonical = parse(&source).unwrap().records()[0].authored_statement();
    let document = parse(&canonical).unwrap();
    let reference = &document.records()[0].statement().left.selections[0].root;
    assert_eq!(reference.opaque(), opaque);
    assert!(parse(r#""a://x\ny" => b://1"#).is_err());
}

#[test]
fn escaped_references_are_measured_after_decoding() {
    let opaque = "\\u00e9".repeat((MAXIMUM_NATIVE_REF_BYTES - "a://".len()) / 2);
    assert!(parse(&format!("\"a://{opaque}\" => b://1")).is_ok());
    assert!(parse(&format!("\"a://{opaque}x\" => b://1")).is_err());
}
