use serde_json::json;

use crate::support::App;

#[tokio::test]
async fn a_connection_lists_its_sources_until_it_is_deleted() {
    let app = App::start().await;
    assert_eq!(
        app.get("/api/v1/providers").await,
        (200, json!([{ "id": "fixture" }]))
    );
    let (_, fields) = app.get("/api/v1/providers/fixture/settings").await;
    assert_eq!(fields[0]["key"], "contents");

    let id = app
        .connect(
            "Shelf",
            r#"
                [sources]
                Films = [{ title = "Paprika", completed = true }]
                Shows = []
            "#,
        )
        .await;
    let (_, connections) = app.get("/api/v1/connections").await;
    assert_eq!(connections[0]["id"], id);
    assert_eq!(connections[0]["providerId"], "fixture");
    assert_eq!(connections[0]["displayName"], "Shelf");
    let (_, sources) = app.get(&format!("/api/v1/connections/{id}/sources")).await;
    assert_eq!(sources[0]["displayName"], "Films");
    assert_eq!(sources[1]["displayName"], "Shows");
    let (_, discovered) = app
        .post(&format!("/api/v1/connections/{id}/discovery"), &json!(null))
        .await;
    assert_eq!(discovered, sources);

    let path = format!("/api/v1/connections/{id}");
    assert_eq!(app.delete(&path).await.0, 204);
    assert_eq!(app.delete(&path).await.0, 404);
    assert_eq!(app.get("/api/v1/connections").await, (200, json!([])));
}

#[tokio::test]
async fn a_connection_that_does_not_open_is_not_stored() {
    let app = App::start().await;
    for (provider, contents, status, code) in [
        (
            "fixture",
            "sources = {}",
            502,
            "provider_authentication_failed",
        ),
        ("fixture", "not contents", 422, "provider_rejected_input"),
        ("other", "", 404, "provider_not_found"),
    ] {
        let (actual, body) = app
            .post(
                "/api/v1/connections",
                &json!({
                    "providerId": provider,
                    "displayName": "Shelf",
                    "settings": { "contents": contents },
                }),
            )
            .await;
        assert_eq!((actual, &body["code"]), (status, &json!(code)), "{body}");
        if status == 422 {
            assert_eq!(body["fieldProblems"][0]["path"], "contents");
        }
    }
    assert_eq!(app.get("/api/v1/connections").await, (200, json!([])));
}

#[tokio::test]
async fn a_connection_keeps_its_secrets_when_other_settings_change() {
    let app = App::start().await;
    let id = app.connect("Shelf", "sources.Films = []").await;
    let source = app.source(&id, "Films").await;
    let path = format!("/api/v1/connections/{id}");
    let (_, renamed) = app
        .patch(&path, &json!({ "displayName": " Basement " }))
        .await;
    assert_eq!(renamed["displayName"], "Basement");

    let configuration = format!("{path}/configuration");
    let settings = json!({ "settings": { "prefix": "Old " } });
    assert_eq!(app.put(&configuration, &settings).await.0, 204);
    assert_eq!(app.source(&id, "Old Films").await, source);
    let (_, stored) = app.get(&configuration).await;
    assert_eq!(stored["settings"], json!({ "prefix": "Old " }));
    assert_eq!(stored["fields"][0]["key"], "contents");

    let settings = json!({ "settings": { "contents": "sources = {}" } });
    let (status, body) = app.put(&configuration, &settings).await;
    assert_eq!(
        (status, &body["code"]),
        (502, &json!("provider_authentication_failed"))
    );
    assert_eq!(app.source(&id, "Old Films").await, source);
}
