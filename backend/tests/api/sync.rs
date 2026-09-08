use serde_json::{Value, json};

use crate::support::{App, is_completed};

#[tokio::test]
async fn a_run_waits_for_a_review() {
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
    let source = app.source(&server, "Films").await;
    let destination = app.source(&tracker, "Anime").await;

    let run = app.compare(&source, &destination).await;
    assert_eq!(run["status"], "completed");
    assert_eq!(app.run_detail(&run, "writes").await, json!([]));

    app.write(
        "mappings.trk",
        "com.imdb://title/tt0851578 <=> co.anilist://media/1943",
    );
    let run = app.compare(&source, &destination).await;
    assert_eq!(
        (&run["status"], &run["changes"], &run["source"]["name"]),
        (
            &json!("awaiting_review"),
            &json!(1),
            &json!("Server · Films")
        )
    );
    let writes = app.run_detail(&run, "writes").await;
    assert_eq!(writes[0]["destination"]["title"], "Papurika");
    assert_eq!(writes[0]["contributors"][0]["title"], "Paprika");
    assert_eq!(writes[0]["status"], "review");
    assert_eq!(
        app.run_detail(&run, "unmatched").await,
        json!([{ "key": "home video", "title": "Home video", "count": 1 }])
    );

    let run_path = format!("/api/v1/sync/runs/{}", run["id"].as_str().unwrap());
    let (_, cancelled) = app.post(&format!("{run_path}/cancel"), &Value::Null).await;
    assert_eq!(cancelled["status"], "cancelled");
    let (status, body) = app.post(&format!("{run_path}/apply"), &Value::Null).await;
    assert_eq!(
        (status, &body["code"]),
        (409, &json!("run_not_awaiting_review"))
    );
    let (_, page) = app
        .get(&format!("/api/v1/sources/{destination}/items"))
        .await;
    assert!(!is_completed(&page["items"][0]));

    app.write("mappings.trk", "not a mapping");
    let run = app.compare(&source, &destination).await;
    assert_eq!(run["status"], "failed");
    assert!(
        run["error"]
            .as_str()
            .unwrap()
            .contains("mappings.trk is invalid on line 1")
    );
    let (_, runs) = app.get("/api/v1/sync/runs").await;
    assert_eq!(runs.as_array().unwrap().len(), 3);
    assert_eq!(runs[0], run);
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
                limits = [0.05]
            "#,
        )
        .await;
    let source = app.source(&server, "Films").await;
    let destination = app.source(&tracker, "Films").await;

    let run = app.compare(&source, &destination).await;
    let run = app.apply(&run).await;
    assert_eq!(
        (&run["status"], &run["applied"], &run["failed"]),
        (&json!("completed"), &json!(1), &json!(1))
    );
    let writes = app.run_detail(&run, "writes").await;
    assert_eq!(writes[0]["destination"]["title"], "Paprika");
    assert_eq!(writes[0]["status"], "failed");
    assert_eq!(writes[0]["attempts"], 2);
    assert!(writes[0]["error"].is_string());
    assert_eq!(writes[1]["status"], "applied");
    assert_eq!(writes[1]["error"], json!(null));

    let (_, page) = app
        .get(&format!("/api/v1/sources/{destination}/items"))
        .await;
    assert!(!is_completed(&page["items"][0]));
    assert!(is_completed(&page["items"][1]));
    let run = app.compare(&source, &destination).await;
    assert_eq!(run["changes"], 1);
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
    let source = app.source(&server, "Films").await;
    let destination = app.source(&tracker, "Anime").await;

    let run = app.compare(&source, &destination).await;
    let run = app.apply(&run).await;
    assert_eq!(run["applied"], 1);
    let (_, page) = app
        .get(&format!("/api/v1/sources/{destination}/items"))
        .await;
    assert_eq!(page["items"][0]["title"], "Papurika");
    assert!(is_completed(&page["items"][0]));
}

#[tokio::test]
async fn watched_episodes_become_progress() {
    let app = App::start().await;
    let server = app
        .connect(
            "Server",
            r#"
                sources.Shows = [{
                    title = "Mononoke",
                    references = ["com.thetvdb://series/80644"],
                    seasons = [[true, true, false], [true, true, true]],
                }]
            "#,
        )
        .await;
    let tracker = app
        .connect(
            "Tracker",
            r#"
                sources.Anime = [
                    { title = "Mononoke", references = ["co.anilist://media/2246"], episodes = 3, progress = 1 },
                ]
                catalog = [{ title = "Mononoke 2", references = ["co.anilist://media/2247"], episodes = 3 }]
            "#,
        )
        .await;
    app.write(
        "mappings.trk",
        "com.thetvdb://series/80644 :: episode(season=1, episode=1..3) <=> co.anilist://media/2246 :: episode(episode=1..3)\n\
         com.thetvdb://series/80644 :: episode(season=2, episode=1..3) <=> co.anilist://media/2247 :: episode(episode=1..3)\n",
    );
    let source = app.source(&server, "Shows").await;
    let destination = app.source(&tracker, "Anime").await;

    let run = app.compare(&source, &destination).await;
    let progress = json!({ "field": { "kind": "progress", "axis": "episode" }, "value": { "kind": "count", "value": 2 } });
    let writes = app.run_detail(&run, "writes").await;
    assert_eq!(writes[0]["fields"], json!([progress]));
    assert_eq!(app.run_detail(&run, "unmatched").await, json!([]));
    app.apply(&run).await;
    let (_, page) = app
        .get(&format!("/api/v1/sources/{destination}/items"))
        .await;
    assert_eq!(page["items"][0]["fields"][1], progress);
    assert!(!is_completed(&page["items"][0]));
    assert!(is_completed(&page["items"][1]));

    let run = app.compare(&destination, &source).await;
    assert_eq!(run["changes"], 0);
}

#[tokio::test]
async fn a_change_can_be_left_out() {
    let app = App::start().await;
    let watched = r#"sources.Films = [
        { title = "Paprika", references = ["a://1"], completed = true },
        { title = "Perfect Blue", references = ["a://2"], completed = true },
    ]"#;
    let source = app.connect("Source", watched).await;
    let tracker = app
        .connect("Tracker", &watched.replace(", completed = true", ""))
        .await;
    let source = app.source(&source, "Films").await;
    let destination = app.source(&tracker, "Films").await;

    let run = app.compare(&source, &destination).await;
    let writes = app.run_detail(&run, "writes").await;
    let write = format!(
        "/api/v1/sync/runs/{}/writes/{}",
        run["id"].as_str().unwrap(),
        writes[0]["id"].as_str().unwrap()
    );
    let (status, skipped) = app.patch(&write, &json!({ "include": false })).await;
    assert_eq!((status, &skipped["status"]), (200, &json!("skipped")));

    let run = app.apply(&run).await;
    assert_eq!((&run["changes"], &run["applied"]), (&json!(1), &json!(1)));
    let (status, body) = app.patch(&write, &json!({ "include": true })).await;
    assert_eq!(
        (status, &body["code"]),
        (409, &json!("run_not_awaiting_review"))
    );
}

#[tokio::test]
async fn a_trusted_policy_writes_without_a_review() {
    let app = App::start().await;
    let watched =
        r#"sources.Films = [{ title = "Paprika", references = ["a://1"], completed = true }]"#;
    let source = app.connect("Source", watched).await;
    let tracker = app
        .connect("Tracker", &watched.replace(", completed = true", ""))
        .await;
    let source = app.source(&source, "Films").await;
    let destination = app.source(&tracker, "Films").await;

    let policy = app.policy(&source, &destination, true).await;
    let run = app.run(&policy).await;
    assert_eq!(run["status"], "awaiting_review");
    let path = format!("/api/v1/sync/policies/{policy}");
    let (status, body) = app.post(&format!("{path}/runs"), &Value::Null).await;
    assert_eq!((status, &body["code"]), (409, &json!("run_in_progress")));
    let cancel = format!("/api/v1/sync/runs/{}/cancel", run["id"].as_str().unwrap());
    app.post(&cancel, &Value::Null).await;

    let mut settings = json!({
        "displayName": "Films",
        "source": source,
        "destination": destination,
        "intervalMinutes": 60,
        "requiresReview": false,
    });
    let (status, changed) = app.put(&path, &settings).await;
    assert_eq!((status, &changed["displayName"]), (200, &json!("Films")));
    assert!(changed["nextRunAt"].is_string());
    let run = app.run(&policy).await;
    assert_eq!(
        (&run["status"], &run["applied"], &run["policyName"]),
        (&json!("completed"), &json!(1), &json!("Films"))
    );

    settings["destination"] = settings["source"].clone();
    assert_eq!(app.put(&path, &settings).await.0, 422);
    assert_eq!(app.delete(&path).await.0, 204);
    let (_, runs) = app.get("/api/v1/sync/runs").await;
    assert_eq!(runs, json!([]));
}

#[tokio::test]
async fn progress_never_goes_back() {
    let app = App::start().await;
    let shows = r#"sources.Shows = [{ title = "Mononoke", references = ["a://1"], episodes = 12, progress = 5 }]"#;
    let source = app.connect("Source", shows).await;
    let source = app.source(&source, "Shows").await;
    for (progress, status, expected) in [(3, "applied", 5), (7, "unchanged", 7)] {
        let contents = shows.replace("progress = 5", "progress = 1");
        let meanwhile = format!(
            r#"meanwhile = [{{ title = "Mononoke", references = ["a://1"], episodes = 12, progress = {progress}, revision = 4 }}]"#
        );
        let connection = app
            .connect(status, &format!("{contents}\n{meanwhile}"))
            .await;
        let destination = app.source(&connection, "Shows").await;
        let run = app.compare(&source, &destination).await;
        let run = app.apply(&run).await;
        assert_eq!(run["status"], "completed");
        assert_eq!(app.run_detail(&run, "writes").await[0]["status"], status);
        let (_, page) = app
            .get(&format!("/api/v1/sources/{destination}/items"))
            .await;
        assert_eq!(page["items"][0]["fields"][1]["value"]["value"], expected);
    }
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
    let source = app.source(&empty, "Films").await;
    for library in ["Films", "Shows"] {
        let library = app.source(&broken, library).await;
        if app.scanned(&library).await["status"] == "complete" {
            continue;
        }
        let run = app.compare(&source, &library).await;
        assert_eq!(run["status"], "failed");
        let error = run["error"].as_str().unwrap();
        assert!(error.ends_with("has not been read yet"), "{error}");
        return;
    }
    panic!("one of the libraries should be missing");
}

#[tokio::test]
async fn unknown_runs_and_libraries_are_not_found() {
    let app = App::start().await;
    let missing = "00000000-0000-0000-0000-000000000000";
    let path = format!("/api/v1/sync/policies/{missing}/runs");
    let (status, body) = app.post(&path, &Value::Null).await;
    assert_eq!((status, &body["code"]), (404, &json!("policy_not_found")));
    for path in ["", "/writes", "/unmatched"] {
        let (status, body) = app.get(&format!("/api/v1/sync/runs/{missing}{path}")).await;
        assert_eq!((status, &body["code"]), (404, &json!("run_not_found")));
    }
}
