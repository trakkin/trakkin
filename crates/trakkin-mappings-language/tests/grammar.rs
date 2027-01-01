use trakkin_mappings_language::{
    Argument, Code, Digest, Limits, MAXIMUM_NATIVE_REF_BYTES, check_unique_assertions, parse,
    parse_with_limits,
};

#[test]
fn assertion_ids_never_change() {
    let cases = [
        (
            "example.a://media/100 <=> example.c://anime/200",
            "db38fc46a36198826991bfe4d425d505cf0e4942191c7bd4c46d6cff326fc9a6",
        ),
        (
            "# Different adaptations\nexample.c://anime/200 !<=> example.a://media/100",
            "4a9cab7e8518edadb2ee3cf78e6db9dbf71a42b29bf2d5a448ae02fe60c811de",
        ),
        (
            "example.b://series/400 :: episode(order=aired, season=2, episode=1..12)\n  <=> example.a://media/100 :: episode(episode=1..12)",
            "e17515593aca3ca8cf60cbf19be35b7d34b82f614816266a205809a76c3b37a6",
        ),
        (
            "example.a://media/100 <=> {example.c://anime/200}",
            "fb971c0e24bd190e948d1a1664f9d34e2151ba88f95e0c467bb42f3826b6ac95",
        ),
    ];
    for (source, expected) in cases {
        assert_eq!(
            parse(source).unwrap().records()[0].assertion_id().hex(),
            expected
        );
    }
}

#[test]
fn canonicalization_distinguishes_authored_order_targets_and_direction() {
    fn id(input: &str) -> Digest {
        parse(input).unwrap().records()[0].assertion_id()
    }
    assert_ne!(id("[a://1, a://2] => b://1"), id("[a://2, a://1] => b://1"));
    assert_eq!(
        id("{a://1, a://2} <=> b://1"),
        id("b://1 <=> {a://2, a://1}")
    );
    assert_ne!(id("a://1 => b://1"), id("b://1 => a://1"));
    assert_ne!(id("a://1 <=> b://1"), id("a://1 <=> {b://1}"));
    assert_ne!(
        id("a://1 :: season() => b://1"),
        id("a://1 :: episode() => b://1")
    );
    assert_ne!(
        id("a://1 :: episode() => b://1"),
        id("a://1 :: episode(order=aired) => b://1")
    );
    assert_eq!(id("a://1 => b://1"), id("[a://1 @4] => b://1 @4"));
    assert_eq!(
        id(
            r#"[a://1 :: episode(z={2,1}, a={"x"}, b=2) @slice(0..2/2) @4] => [b://1 @2, b://2 @2]"#
        ),
        id(r#"a://1 :: episode(a=x, b=2, z={1, 2}) @2 => [b://1, b://2]"#)
    );
}

#[test]
fn multiline_records_round_trip_and_keep_exact_revisions() {
    let physical = "  #  Preserve this exact rationale  \r\n#[source \"citation:source\"]\r\n\"a://é 001::X\" :: Chapter(view={\"*\", \"A..B\"}, section=-2..)\r\n  => a://é001::X";
    let source = format!("\r\n{physical}\r\n\r\na://a => b://b\na://c => b://c\n");
    let parsed = parse(&source).unwrap();
    let record = &parsed.records()[0];
    assert_eq!(
        record.metadata().comments,
        ["  Preserve this exact rationale  "]
    );
    assert_eq!(&source[record.span()], format!("{physical}\r\n"));
    assert_eq!(
        *record.revision(),
        Digest::of_bytes(source[record.span()].as_bytes())
    );
    assert_eq!(parsed.records().len(), 3);
    let formatted = parsed.format();
    assert!(!formatted.contains('\r'));
    assert!(formatted.ends_with('\n'));
    let reparsed = parse(&formatted).unwrap();
    assert_eq!(reparsed.format(), formatted);
    for (original, reformatted) in parsed.records().iter().zip(reparsed.records()) {
        assert_eq!(original.assertion_id(), reformatted.assertion_id());
    }
    assert_ne!(record.revision(), reparsed.records()[0].revision());
    assert!(check_unique_assertions([record, &reparsed.records()[0]]).is_err());
}

#[test]
fn grammar_rejects_malformed_input_and_preserves_opaque_references() {
    let cases = [
        "a:// => b://1",
        "A://1 => b://1",
        "a://1=> b://1",
        "a://1 =>b://1",
        "a://1 ! => b://1",
        "a://1 :: episode(x=*) => b://1",
        "a://1 :: episode(x=1.., x=2) => b://1",
        "a://1 :: episode(x={x,\"x\"}) => b://1",
        "a://1 :: episode(x=..) => b://1",
        "a://1 :: episode(x=A..B..C) => b://1",
        "a://1 @0 => b://1",
        "a://1 @01 => b://1",
        "a://1 @slice(0/0..1) => b://1",
        "a://1 @slice(1..0) => b://1",
        "a://1 @slice(0..2) => b://1",
        "a://1@2 => b://1",
        "[] => b://1",
        "{[a://1]} => b://1",
        "a://1 => b://1 # no inline comments",
        "@other something\na://1 => b://1",
        "@using old pin\na://1 => b://1",
        "a://1 :: episode(episode=01..2) => b://1",
        "a://1 :: episode(episode=-0..) => b://1",
        "a://1 :: episode(season=1..2, episode=1..) => b://1",
        "a://1\n\n => b://1",
        "# unattached\n\na://1 => b://1",
        "a://1\n => b://1\nc://1 => d://1",
        r#""a://\ud800" => b://1"#,
        r#""a://\u0000" => b://1"#,
        r#""a://x" => "b://unterminated"#,
    ];
    for source in cases {
        let error = parse(source).expect_err(source);
        assert!(
            source.get(error.span.clone()).is_some(),
            "{source:?}: {error}"
        );
    }
    let document = parse(r#""a://\u00e9/%00/001::x" => b://001"#).unwrap();
    assert_eq!(
        document.records()[0].canonical_statement(),
        "a://é/%00/001::x => b://001"
    );
    assert_eq!(
        parse("a://x :: chapter(view=\"*\") => b://x")
            .unwrap()
            .records()[0]
            .canonical_statement(),
        r#"a://x :: chapter(view="*") => b://x"#
    );
    assert_eq!(
        parse_with_limits(
            "a://1 => b://1",
            Limits {
                selections_per_record: 1,
                ..Limits::default()
            }
        )
        .unwrap_err()
        .code,
        Code::Limit
    );
}

#[test]
fn annotations_are_structured_and_never_continue_a_statement() {
    let source = concat!(
        "# Reviewed by hand\n",
        "#[discovered series native_title premiere]\n",
        "#[source \"https://example.invalid/a\"]\n",
        "a://1 :: episode(n=1..) <=> b://1 :: episode(n=1..)\n",
        "#[discovered link]\n",
        "a://2 => b://2\n",
        "a://3 => b://3\n",
    );
    let parsed = parse(source).unwrap();
    let records = parsed.records();
    assert_eq!(records.len(), 3);
    let metadata = records[0].metadata();
    assert_eq!(metadata.comments, [" Reviewed by hand"]);
    let discovered = metadata.annotation("discovered").unwrap();
    assert_eq!(
        discovered.arguments,
        [
            Argument::Identifier("series".parse().unwrap()),
            Argument::Identifier("native_title".parse().unwrap()),
            Argument::Identifier("premiere".parse().unwrap()),
        ]
    );
    assert_eq!(
        metadata.annotation("source").unwrap().arguments,
        [Argument::Text("https://example.invalid/a".into())]
    );
    assert!(records[1].metadata().annotation("discovered").is_some());
    assert!(records[2].metadata().annotations.is_empty());
    assert_eq!(
        records[0].format(),
        concat!(
            "# Reviewed by hand\n",
            "#[discovered series native_title premiere]\n",
            "#[source \"https://example.invalid/a\"]\n",
            "a://1 :: episode(n=1..) <=> b://1 :: episode(n=1..)\n",
        )
    );
    assert_eq!(
        parse(&records[0].format_without_annotation("discovered"))
            .unwrap()
            .records()[0]
            .metadata()
            .annotations
            .len(),
        1
    );
    for invalid in [
        "#[]\na://1 => b://1\n",
        "#[discovered\na://1 => b://1\n",
        "#[discovered]x\na://1 => b://1\n",
        "#[discovered \"a\"\"b\"]\na://1 => b://1\n",
        "#[1discovered]\na://1 => b://1\n",
        "#[discovered]\n\na://1 => b://1\n",
        "@evidence \"x\"\na://1 => b://1\n",
    ] {
        assert!(parse(invalid).is_err(), "{invalid:?}");
    }
}

#[test]
fn canonical_documents_keep_their_exact_text() {
    let source = "\
# A reviewed subsection of an ongoing sequence.
a://root :: episode(episode=1..) => b://b :: episode(episode=3..)

source-a://extended => {source-b://theatrical}

# These adaptations share a title but contain different material.
example.a://media/104 !<=> {example.d://tv/304}
";
    let document = parse(source).unwrap();
    assert_eq!(document.format(), source);
    check_unique_assertions(document.records()).unwrap();
}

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
