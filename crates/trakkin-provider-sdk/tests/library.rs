use std::{convert::Infallible, time::Duration};

use http::{Request, Response};
use http_body_util::Full;
use prost::{Message, bytes::Bytes};
use trakkin_provider_sdk::{LaunchToken, Timestamp, library::*};

fn client(
    message: impl Message,
) -> Client<
    impl tower::Service<
        Request<tonic::body::Body>,
        Response = Response<Full<Bytes>>,
        Error = Infallible,
    >,
> {
    let mut frame = vec![0];
    frame.extend((message.encoded_len() as u32).to_be_bytes());
    message.encode(&mut frame).unwrap();
    let bytes = Bytes::from(frame);
    let transport = tower::service_fn(move |request: Request<tonic::body::Body>| {
        assert_eq!(request.headers()["x-trakkin-launch-token"], "fixture");
        assert!(request.headers().contains_key("grpc-timeout"));
        let response = Response::builder()
            .header("content-type", "application/grpc")
            .header("grpc-status", "0")
            .body(Full::new(bytes.clone()))
            .unwrap();
        std::future::ready(Ok(response))
    });
    Client::new(
        transport,
        LaunchToken::new("fixture").unwrap(),
        Duration::from_secs(1),
    )
}

fn source() -> Key {
    Key::new("fixture", "catalog")
}

fn item(key: &str) -> Item {
    Item {
        key: key.into(),
        capability_profile: "book".into(),
        ..Default::default()
    }
}

#[tokio::test]
async fn a_provider_can_report_observations_without_a_builtin_channel() {
    let achievements = Observation::new(
        field::Kind::NamedCount("example.arcade://stats/achievements".into()),
        value::Kind::Count(13),
    );
    let mut game = item("1");
    game.capability_profile = "game".into();
    game.state = Some(State {
        fields: vec![achievements.clone()],
        ..Default::default()
    });
    let mut client = client(ListItemsResponse {
        outcome: Some(list_items_response::Outcome::Result(ItemPage {
            items: vec![game],
            cursor: None,
            complete: true,
        })),
    });
    let page = client.list_items(source(), "scan", None, 1).await.unwrap();
    let state = page.items[0].state.as_ref().unwrap();
    assert_eq!(state.fields, [achievements]);
}

#[tokio::test]
async fn receipt_checks_require_the_requested_native_occurrence_and_item() {
    for (item, native, accepted) in [
        ("item", "activity", true),
        ("other", "activity", false),
        ("item", "nearby", false),
    ] {
        let event = Event {
            item: Some(item.into()),
            id: Some(native.into()),
            kind: EventKind::Completed as i32,
            time: Some(Moment {
                kind: Some(moment::Kind::Instant(Timestamp {
                    seconds: 1700000000,
                    nanos: 0,
                })),
            }),
            ..Default::default()
        };
        let response = GetEventResponse {
            outcome: Some(get_event_response::Outcome::Result(event)),
        };
        let mut client = client(response);
        assert_eq!(
            client
                .get_event(source(), "check", "item".into(), "activity".into())
                .await
                .is_ok(),
            accepted
        );
    }
}

#[tokio::test]
async fn reads_require_one_result_for_each_requested_key() {
    let a = ItemResult::outcome("a".into(), Ok(Some(item("a"))));
    let b = ItemResult::outcome("b".into(), Ok(None));
    let mut bad = item("b");
    bad.state = Some(State {
        fields: vec![Observation::new(
            field::Kind::Rating(()),
            value::Kind::Count(5),
        )],
        ..Default::default()
    });
    for (items, valid) in [
        (vec![a.clone(), b.clone()], true),
        (vec![a.clone()], false),
        (vec![a.clone(), a.clone()], false),
        (
            vec![a.clone(), ItemResult::outcome("z".into(), Ok(None))],
            false,
        ),
        (
            vec![
                a.clone(),
                ItemResult::outcome("b".into(), Ok(Some(item("other")))),
            ],
            false,
        ),
        (
            vec![a, ItemResult::outcome("b".into(), Ok(Some(bad)))],
            false,
        ),
    ] {
        let mut client = client(GetItemsResponse {
            outcome: Some(get_items_response::Outcome::Result(Items { items })),
        });
        let result = client
            .get_items(source(), "probe", vec!["a".into(), "b".into()])
            .await;
        if valid {
            assert_eq!(result.unwrap().items[1], b);
        } else {
            assert!(matches!(
                result,
                Err(ClientError::Provider(Failure {
                    kind: FailureKind::InvalidData,
                    ..
                }))
            ));
        }
    }
}

#[tokio::test]
async fn partial_batch_keeps_only_unique_confirmations() {
    let mut wrong = WriteResult::applied(item("other"));
    wrong.item = "d".into();
    let response = WriteResponse {
        outcome: Some(write_response::Outcome::Result(Writes {
            results: vec![
                WriteResult::applied(item("b")),
                WriteResult::applied(item("a")),
                wrong,
                WriteResult::applied(item("b")),
                WriteResult::applied(item("unexpected")),
            ],
        })),
    };
    let mut client = client(response);
    let writes = ["a", "b", "c", "d"]
        .into_iter()
        .map(|key| Write {
            operation: Operation::Update as i32,
            operation_id: format!("fixture-{key}").into_bytes(),
            item: key.into(),
            fields: vec![FieldValue::new(
                field::Kind::Completed(()),
                value::Kind::Flag(true),
            )],
            ..Default::default()
        })
        .collect();
    let results = client
        .write(source(), "dispatch", writes)
        .await
        .unwrap()
        .results;
    assert_eq!(results.len(), 4);
    assert_eq!(results[0], WriteResult::applied(item("a")));
    for (result, key) in results[1..].iter().zip(["b", "c", "d"]) {
        assert_eq!(result.item, key);
        assert!(matches!(
            result.outcome,
            Some(write_result::Outcome::Uncertain(_))
        ));
    }
}

#[test]
fn only_a_single_dated_play_dates_a_completion() {
    let at = |seconds| Some(Timestamp { seconds, nanos: 0 });
    for (completed, plays, last_played, expected) in [
        (true, Some(1), at(10), at(10)),
        (true, None, at(10), at(10)),
        (true, Some(2), at(10), None),
        (false, Some(1), at(10), None),
        (true, Some(1), at(-62_135_596_800), None),
        (true, Some(1), None, None),
    ] {
        let observed = Observation::completed(completed, plays, last_played);
        assert_eq!(observed.changed_at, expected);
    }
}

#[tokio::test]
async fn fields_from_a_newer_provider_are_skipped_without_losing_the_rest() {
    let note = || field::Kind::Note(());
    let known = Observation::new(note(), value::Kind::Text("kept".into()));
    let mut found = item("a");
    // An unknown member of a oneof decodes as an empty one.
    found.state = Some(State {
        fields: vec![
            known.clone(),
            Observation {
                field: Some(Field { kind: None }),
                ..known.clone()
            },
            Observation {
                value: Some(Value { kind: None }),
                ..Observation::new(field::Kind::Status(()), value::Kind::Flag(true))
            },
        ],
        ..Default::default()
    });
    let mut library = client(GetItemsResponse {
        outcome: Some(get_items_response::Outcome::Result(Items {
            items: vec![ItemResult::outcome("a".into(), Ok(Some(found)))],
        })),
    });
    let items = library
        .get_items(source(), "probe", vec!["a".into()])
        .await
        .unwrap();
    let Some(item_result::Outcome::Found(found)) = &items.items[0].outcome else {
        panic!("the item was lost")
    };
    assert_eq!(found.state.as_ref().unwrap().fields, [known]);

    let field = |kind| FieldProfile {
        field: Some(Field { kind }),
        note_limit: Some(10),
        ..Default::default()
    };
    let mut library = client(DescribeResponse {
        outcome: Some(describe_response::Outcome::Result(Profile {
            capability_profiles: vec![CapabilityProfile {
                id: "book".into(),
                fields: vec![field(Some(note())), field(None)],
                ..Default::default()
            }],
            ..Default::default()
        })),
    });
    let profile = library.describe(source(), "probe").await.unwrap();
    assert_eq!(profile.capability_profiles[0].fields.len(), 1);
}
