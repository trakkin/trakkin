use serde_json::json;

use crate::support::App;

#[tokio::test]
async fn lists_the_sources_of_a_connection_and_their_items() {
    let app = App::new(
        r#"
        [shelf]
        name = "Shelf"
        command = "FIXTURE"
        settings.contents = '''
            [sources]
            Films = [{ title = "Paprika", completed = true }]
            Shows = []
        '''
    "#,
    );
    assert_eq!(
        app.get("/api/v1/connections").await,
        (200, json!([{ "id": "shelf", "name": "Shelf" }]))
    );
    assert_eq!(
        app.get("/api/v1/connections/shelf/sources").await,
        (
            200,
            json!([{ "key": "films", "name": "Films" }, { "key": "shows", "name": "Shows" }])
        )
    );
    assert_eq!(
        app.get("/api/v1/connections/shelf/sources/films/items")
            .await,
        (
            200,
            json!([{ "key": "paprika", "title": "Paprika", "references": [], "completed": true }])
        )
    );
}

#[tokio::test]
async fn reports_what_went_wrong_with_a_connection() {
    let app = App::new(
        r#"
        [shelf]
        name = "Shelf"
        command = "FIXTURE"
        settings.contents = 'sources = { Shows = [] }'

        [signed-out]
        name = "Signed out"
        command = "FIXTURE"
        settings.contents = 'sources = {}'

        [misconfigured]
        name = "Misconfigured"
        command = "FIXTURE"

        [missing]
        name = "Missing"
        command = "/does/not/exist"
    "#,
    );
    for (path, status, code) in [
        ("shelf/sources/films/items", 404, "not_found"),
        ("signed-out/sources", 502, "provider_authentication_failed"),
        ("misconfigured/sources", 502, "provider_rejected_settings"),
        ("missing/sources", 502, "provider_unavailable"),
        ("unknown/sources", 404, "connection_not_found"),
    ] {
        let (actual, body) = app.get(&format!("/api/v1/connections/{path}")).await;
        assert_eq!(
            (actual, &body["code"]),
            (status, &json!(code)),
            "{path}: {body}"
        );
    }
}
