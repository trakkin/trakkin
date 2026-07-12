use serde_json::json;

use crate::support::App;

#[tokio::test]
async fn previews_the_changes_between_two_libraries() {
    let app = App::start().await;
    let server = app
        .connect(
            "Server",
            r#"
                sources.Films = [
                    { title = "Paprika", references = ["com.imdb://title/tt0851578"], completed = true },
                    { title = "Home video", completed = true },
                ]
            "#,
        )
        .await;
    let tracker = app
        .connect(
            "Tracker",
            r#"
                sources.Anime = [{ title = "Papurika", references = ["co.anilist://media/1943"] }]
            "#,
        )
        .await;
    let destination = app.source(&tracker, "Anime").await;
    let request = json!({
        "source": app.source(&server, "Films").await,
        "destination": destination,
    });

    let (status, plan) = app.post("/api/v1/sync/preview", &request).await;
    assert_eq!(status, 200, "{plan}");
    assert_eq!(plan["changes"], json!([]));
    assert_eq!(plan["unmatched"].as_array().unwrap().len(), 2);

    app.write(
        "mappings.trk",
        "com.imdb://title/tt0851578 <=> co.anilist://media/1943",
    );
    let (_, plan) = app.post("/api/v1/sync/preview", &request).await;
    assert_eq!(plan["changes"][0]["item"]["title"], "Paprika");
    assert_eq!(plan["changes"][0]["destination"]["title"], "Papurika");
    assert_eq!(plan["unmatched"][0]["title"], "Home video");

    app.write("mappings.trk", "not a mapping");
    let (status, body) = app.post("/api/v1/sync/preview", &request).await;
    assert_eq!((status, &body["code"]), (422, &json!("invalid_mappings")));
}

#[tokio::test]
async fn a_run_reports_every_write() {
    let app = App::start().await;
    let server = app
        .connect(
            "Server",
            r#"
                sources.Films = [
                    { title = "Paprika", references = ["com.imdb://title/tt0851578"], completed = true },
                    { title = "Perfect Blue", references = ["com.imdb://title/tt0156887"], completed = true },
                ]
            "#,
        )
        .await;
    let tracker = app
        .connect(
            "Tracker",
            r#"
                sources.Films = [
                    { title = "Paprika", references = ["com.imdb://title/tt0851578"], read_only = true },
                    { title = "Perfect Blue", references = ["com.imdb://title/tt0156887"] },
                ]
            "#,
        )
        .await;
    let destination = app.source(&tracker, "Films").await;
    let request = json!({
        "source": app.source(&server, "Films").await,
        "destination": destination,
    });

    let (status, run) = app.post("/api/v1/sync/runs", &request).await;
    assert_eq!(status, 200, "{run}");
    assert_eq!(run["writes"][0]["item"]["title"], "Paprika");
    assert_eq!(run["writes"][0]["error"]["code"], "provider_unsupported");
    assert_eq!(run["writes"][1]["item"]["title"], "Perfect Blue");
    assert_eq!(run["writes"][1]["error"], json!(null));

    let (_, page) = app
        .get(&format!("/api/v1/sources/{destination}/items"))
        .await;
    assert_eq!(page["items"][0]["completed"], false);
    assert_eq!(page["items"][1]["completed"], true);

    let (_, run) = app.post("/api/v1/sync/runs", &request).await;
    assert_eq!(run["writes"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_run_adds_films_the_destination_does_not_track_yet() {
    let app = App::start().await;
    let server = app
        .connect(
            "Server",
            r#"
                sources.Films = [
                    { title = "Paprika", references = ["com.imdb://title/tt0851578"], completed = true },
                ]
            "#,
        )
        .await;
    let tracker = app
        .connect(
            "Tracker",
            r#"
                sources.Anime = []
                catalog = [{ title = "Papurika", references = ["co.anilist://media/1943"] }]
            "#,
        )
        .await;
    app.write(
        "mappings.trk",
        "com.imdb://title/tt0851578 <=> co.anilist://media/1943",
    );
    let destination = app.source(&tracker, "Anime").await;
    let request = json!({
        "source": app.source(&server, "Films").await,
        "destination": destination,
    });

    let (status, run) = app.post("/api/v1/sync/runs", &request).await;
    assert_eq!(status, 200, "{run}");
    assert_eq!(run["writes"][0]["destination"]["title"], "Papurika");
    assert_eq!(run["writes"][0]["error"], json!(null));
    assert_eq!(run["unmatched"], json!([]));

    let (_, page) = app
        .get(&format!("/api/v1/sources/{destination}/items"))
        .await;
    assert_eq!(page["items"][0]["completed"], true);
}

#[tokio::test]
async fn a_library_that_was_never_read_cannot_be_compared() {
    let app = App::start().await;
    let empty = app.connect("Empty", "sources.Films = []").await;
    let broken = app
        .connect(
            "Broken",
            "sources = { Films = [], Shows = [] }\nlater = [{}]",
        )
        .await;
    for library in ["Films", "Shows"] {
        let library = app.source(&broken, library).await;
        if app.scanned(&library).await["status"] == "complete" {
            continue;
        }
        let (status, body) = app
            .post(
                "/api/v1/sync/preview",
                &json!({ "source": app.source(&empty, "Films").await, "destination": library }),
            )
            .await;
        assert_eq!((status, &body["code"]), (409, &json!("source_not_scanned")));
        return;
    }
    panic!("one of the libraries should be missing");
}
