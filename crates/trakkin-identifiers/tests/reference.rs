use trakkin_identifiers::{MAXIMUM_NATIVE_REF_BYTES, NativeRef};

#[test]
fn opaque_ids_keep_their_exact_spelling_through_serialization() {
    for opaque in ["a://b", "a%20b", " a b ", "参照/é", "参照/e\u{301}"] {
        let value = format!("a_1.b-c://{opaque}");
        let reference: NativeRef = value.parse().unwrap();
        assert_eq!(reference.namespace(), "a_1.b-c");
        assert_eq!(reference.opaque(), opaque);
        let json = serde_json::to_string(&reference).unwrap();
        assert_eq!(
            serde_json::from_str::<NativeRef>(&json).unwrap().as_str(),
            value
        );
    }
}

#[test]
fn malformed_namespaces_and_control_characters_are_rejected_on_input() {
    for value in [
        "",
        "a:opaque",
        "://opaque",
        "a.B://opaque",
        "1a://opaque",
        "_a://opaque",
        "é://opaque",
        "a+b://opaque",
        "a b://opaque",
        "a://",
        "a://x\0y",
        "a://x\ny",
        "a://x\ty",
        "a://x\u{7f}y",
        "a://x\u{85}y",
    ] {
        let json = serde_json::to_string(value).unwrap();
        assert!(
            serde_json::from_str::<NativeRef>(&json).is_err(),
            "{value:?}"
        );
    }
}

#[test]
fn the_reference_limit_includes_the_namespace_and_counts_utf8_bytes() {
    let mut value = String::from("a://");
    value.push_str(&"é".repeat((MAXIMUM_NATIVE_REF_BYTES - value.len()) / 2));
    assert!(NativeRef::is_valid(&value));
    value.push('x');
    assert!(!NativeRef::is_valid(&value));
}
