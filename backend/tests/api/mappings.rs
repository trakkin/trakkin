use std::time::Duration;

use serde_json::{Value, json};
use tokio::time::sleep;
use trakkin_mappings_corpus::testing::Repository;

use crate::support::App;

const FILM: &str = "a://title/1 <=> b://media/1\n";

async fn checked(app: &App, revision: Option<&str>) -> Value {
    let mut sources = Value::Null;
    for _ in 0..200 {
        (_, sources) = app.get("/api/v1/mappings/sources").await;
        if !sources[0]["checkedAt"].is_null()
            && revision.is_none_or(|revision| sources[0]["revision"] == revision)
        {
            return sources[0].clone();
        }
        sleep(Duration::from_millis(50)).await;
    }
    panic!("the source was not checked: {sources}");
}

#[tokio::test]
async fn a_run_uses_the_mappings_of_every_source() {
    let app = App::start().await;
    let server = app
        .connect(
            "Server",
            r#"
                sources.Films = [
                    { title = "Paprika", references = ["a://title/1"], completed = true },
                    { title = "Perfect Blue", references = ["a://title/2"], completed = true },
                ]
            "#,
        )
        .await;
    let tracker = app
        .connect(
            "Tracker",
            r#"
                sources.Anime = [
                    { title = "Papurika", references = ["b://media/1"] },
                    { title = "Pāfekuto Burū", references = ["b://media/2"] },
                ]
            "#,
        )
        .await;
    let source = app.source(&server, "Films").await;
    let destination = app.source(&tracker, "Anime").await;

    let repository = Repository::example();
    repository.write("mappings/a+b/12/3.trk", FILM);
    let first = repository.commit();
    let request = json!({
        "displayName": "Community",
        "repository": repository.root(),
        "branch": "main",
    });
    let (status, added) = app.post("/api/v1/mappings/sources", &request).await;
    assert_eq!(status, 201, "{added}");
    let (status, _) = app.post("/api/v1/mappings/sources", &request).await;
    assert_eq!(status, 409);
    let current = checked(&app, Some(first.as_str())).await;
    assert_eq!(current["mappingCount"], 1);
    let run = app.compare(&source, &destination).await;
    assert_eq!(run["changes"], 1);

    let path = format!("/api/v1/mappings/sources/{}", added["id"].as_str().unwrap());
    repository.write(
        "mappings/a+b/12/3.trk",
        format!("{FILM}a://title/2 <=> b://media/2\n"),
    );
    let second = repository.commit();
    let (status, _) = app.post(&format!("{path}/check"), &Value::Null).await;
    assert_eq!(status, 202);
    checked(&app, Some(second.as_str())).await;
    let run = app.compare(&source, &destination).await;
    assert_eq!(run["changes"], 2);

    app.write(
        "mappings.trk",
        "# Another film\na://title/2 !<=> b://media/2",
    );
    let run = app.compare(&source, &destination).await;
    assert_eq!(run["changes"], 1);

    let (status, _) = app.delete(&path).await;
    assert_eq!(status, 204);
    let run = app.compare(&source, &destination).await;
    assert_eq!(run["changes"], Value::from(0));
    assert_eq!(app.delete(&path).await.0, 404);
}

#[tokio::test]
async fn a_source_that_cannot_be_read_says_why() {
    let app = App::start().await;
    let repository = Repository::example();
    repository.write("mappings/a+b/12/3.trk", "not a mapping\n");
    repository.commit();
    for (repository, branch) in [
        ("http://example.invalid/mappings", "main"),
        (repository.root().to_str().unwrap(), "refs/heads/main"),
    ] {
        let request = json!({ "displayName": "Bad", "repository": repository, "branch": branch });
        let (status, _) = app.post("/api/v1/mappings/sources", &request).await;
        assert_eq!(status, 422, "{repository} {branch}");
    }

    let request =
        json!({ "displayName": "Broken", "repository": repository.root(), "branch": "main" });
    app.post("/api/v1/mappings/sources", &request).await;
    let source = checked(&app, None).await;
    assert_eq!(source["revision"], Value::Null);
    assert!(source["error"].as_str().unwrap().contains("a+b/12/3.trk"));
}
