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
    assert_eq!(
        app.get(&format!("/api/v1/connections/{id}/sources")).await,
        (
            200,
            json!([{ "key": "films", "name": "Films" }, { "key": "shows", "name": "Shows" }])
        )
    );
    assert_eq!(
        app.get(&format!("/api/v1/connections/{id}/sources/films/items"))
            .await,
        (
            200,
            json!([{ "key": "paprika", "title": "Paprika", "references": [], "completed": true }])
        )
    );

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
        ("fixture", "not contents", 502, "provider_rejected_settings"),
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
    }
    assert_eq!(app.get("/api/v1/connections").await, (200, json!([])));

    let id = app.connect("Shelf", "sources = { Films = [] }").await;
    let (status, body) = app
        .get(&format!("/api/v1/connections/{id}/sources/shows/items"))
        .await;
    assert_eq!((status, &body["code"]), (404, &json!("not_found")));
}
