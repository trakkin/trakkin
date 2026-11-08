use std::{convert::Infallible, time::Duration};

use axum::{
    body::Bytes,
    http::{Request, Response},
};
use http_body_util::Full;
use prost::Message;
use trakkin_provider_sdk::{LaunchToken, library::*};

fn reply(
    message: impl Message,
) -> impl tower::Service<Request<tonic::body::Body>, Response = Response<Full<Bytes>>, Error = Infallible>
{
    let mut frame = vec![0];
    frame.extend((message.encoded_len() as u32).to_be_bytes());
    message.encode(&mut frame).unwrap();
    let bytes = Bytes::from(frame);
    tower::service_fn(move |request: Request<tonic::body::Body>| {
        assert_eq!(request.headers()["x-trakkin-launch-token"], "fixture");
        assert!(request.headers().contains_key("grpc-timeout"));
        let response = Response::builder()
            .header("content-type", "application/grpc")
            .header("grpc-status", "0")
            .body(Full::new(bytes.clone()))
            .unwrap();
        std::future::ready(Ok(response))
    })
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
                kind: Some(moment::Kind::Instant(trakkin_provider_sdk::Timestamp {
                    seconds: 1700000000,
                    nanos: 0,
                })),
            }),
            ..Default::default()
        };
        let response = GetEventResponse {
            outcome: Some(get_event_response::Outcome::Result(event)),
        };
        let mut client = Client::new(
            reply(response),
            LaunchToken::new("fixture").unwrap(),
            Duration::from_secs(1),
        );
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
async fn malicious_get_replies_cannot_become_absences() {
    let absent = || ItemResult::absent("a".into());
    let mut wrong = ItemResult::found(item("other"));
    wrong.key = "b".into();
    let mut bad = item("b");
    bad.state = Some(State {
        fields: vec![Observation::new(
            field::Kind::Rating(()),
            value::Kind::Count(5),
        )],
        ..Default::default()
    });
    for items in [
        vec![absent()],
        vec![absent(), absent()],
        vec![absent(), ItemResult::absent("z".into())],
        vec![absent(), wrong],
        vec![absent(), ItemResult::found(bad)],
    ] {
        let response = GetItemsResponse {
            outcome: Some(get_items_response::Outcome::Result(Items { items })),
        };
        let mut client = Client::new(
            reply(response),
            LaunchToken::new("fixture").unwrap(),
            Duration::from_secs(1),
        );
        assert!(matches!(
            client
                .get_items(source(), "probe", vec!["a".into(), "b".into()])
                .await,
            Err(ClientError::Provider(Failure {
                kind: FailureKind::InvalidData,
                ..
            }))
        ));
    }
}

#[tokio::test]
async fn partial_batch_keeps_only_unique_confirmations() {
    let response = WriteResponse {
        outcome: Some(write_response::Outcome::Result(Writes {
            results: vec![
                WriteResult::applied(item("a")),
                WriteResult::applied(item("b")),
                WriteResult::applied(item("b")),
                WriteResult::applied(item("unexpected")),
            ],
        })),
    };
    let mut client = Client::new(
        reply(response),
        LaunchToken::new("fixture").unwrap(),
        Duration::from_secs(1),
    );
    let writes = ["a", "b", "c"]
        .into_iter()
        .map(|key| Write {
            operation: trakkin_provider_sdk::library::Operation::Update as i32,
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
    assert_eq!(results.len(), 3);
    assert_eq!(results[0], WriteResult::applied(item("a")));
    for (result, key) in results[1..].iter().zip(["b", "c"]) {
        assert_eq!(result.item, key);
        assert!(matches!(
            result.outcome,
            Some(write_result::Outcome::Uncertain(_))
        ));
    }
}
