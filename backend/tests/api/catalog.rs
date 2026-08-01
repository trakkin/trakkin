use std::time::Duration;

use serde_json::json;
use tokio::time::sleep;

use crate::support::{App, is_completed};

#[tokio::test]
async fn a_new_library_is_scanned_and_can_be_searched() {
    let app = App::start().await;
    let shelf = app
        .connect(
            "Shelf",
            r#"
                busy = [10]
                sources.Films = [
                    { title = "Perfect Blue" },
                    { title = "Millennium Actress" },
                    { title = "Paprika", references = ["com.imdb://title/tt0851578"], completed = true },
                ]
            "#,
        )
        .await;
    let source = app.source(&shelf, "Films").await;
    let scan = app.scanned(&source).await;
    assert_eq!(
        (&scan["status"], &scan["itemCount"]),
        (&json!("complete"), &json!(3))
    );

    let items = format!("/api/v1/sources/{source}/items");
    let (_, first) = app.get(&format!("{items}?limit=2")).await;
    assert_eq!(first["items"][0]["title"], "Millennium Actress");
    assert_eq!(
        first["items"][1],
        json!({
            "key": "paprika",
            "title": "Paprika",
            "addresses": ["com.imdb://title/tt0851578"],
            "extents": [],
            "fields": [{ "field": { "kind": "completed" }, "value": { "kind": "flag", "value": true } }],
            "children": 0,
        })
    );
    let cursor = first["nextCursor"].as_str().unwrap();
    let (_, second) = app.get(&format!("{items}?limit=2&cursor={cursor}")).await;
    assert_eq!(second["items"][0]["title"], "Perfect Blue");
    assert_eq!(second["nextCursor"], json!(null));

    let (_, found) = app.get(&format!("{items}?search=BLUE")).await;
    assert_eq!(found["items"].as_array().unwrap().len(), 1);
    for query in ["limit=0", "cursor=60"] {
        let (status, body) = app.get(&format!("{items}?{query}")).await;
        assert_eq!((status, &body["code"]), (422, &json!("invalid_request")));
    }
}

#[tokio::test]
async fn a_show_contains_its_seasons_and_episodes() {
    let app = App::start().await;
    let shelf = app
        .connect(
            "Shelf",
            r#"
                sources.Shows = [{
                    title = "Paranoia Agent",
                    references = ["com.thetvdb://series/78881"],
                    seasons = [[true, true, false, false, false, false, false, false, false, false]],
                }]
            "#,
        )
        .await;
    let source = app.source(&shelf, "Shows").await;
    let items = format!("/api/v1/sources/{source}/items");

    let (_, shows) = app.get(&items).await;
    assert_eq!(shows["items"].as_array().unwrap().len(), 1);
    assert_eq!(shows["items"][0]["children"], 1);
    let (_, episodes) = app
        .get(&format!("{items}?parent=paranoia%20agent-1&limit=9"))
        .await;
    assert_eq!(episodes["items"][8]["title"], "Episode 9");
    let cursor = episodes["nextCursor"].as_str().unwrap();
    let (_, last) = app
        .get(&format!(
            "{items}?parent=paranoia%20agent-1&cursor={cursor}"
        ))
        .await;
    assert_eq!(last["items"][0]["title"], "Episode 10");

    let (_, episode) = app.get(&format!("{items}/paranoia%20agent-1-2")).await;
    assert_eq!(
        episode["addresses"],
        json!(["com.thetvdb://series/78881 :: episode(season=1, episode=2)"])
    );
    assert_eq!(episode["ancestors"][0]["title"], "Paranoia Agent");
    assert_eq!(episode["ancestors"][1]["title"], "Season 1");
    let (status, body) = app.get(&format!("{items}/missing")).await;
    assert_eq!((status, &body["code"]), (404, &json!("item_not_found")));
}

#[tokio::test]
async fn a_scan_replaces_what_an_earlier_scan_found() {
    let app = App::start().await;
    let shelf = app
        .connect(
            "Shelf",
            r#"
                sources.Films = [{ title = "Paprika" }]
                later = [{ Films = [{ title = "Paprika", completed = true }, { title = "Akira" }] }, {}]
            "#,
        )
        .await;
    let source = app.source(&shelf, "Films").await;
    app.scan(&source).await;
    let (_, page) = app.get(&format!("/api/v1/sources/{source}/items")).await;
    assert_eq!(page["items"][0]["title"], "Akira");
    assert!(is_completed(&page["items"][1]));

    let scan = app.scan(&source).await;
    assert_eq!(scan["status"], "failed");
    assert_eq!(scan["error"], "this library no longer exists");
    let (_, unchanged) = app.get(&format!("/api/v1/sources/{source}/items")).await;
    assert_eq!(unchanged, page);
}

#[tokio::test]
async fn a_write_during_a_scan_is_kept() {
    let app = App::start().await;
    let films = r#"
        { title = "Akira", references = ["com.imdb://title/tt0094625"] },
        { title = "Paprika" },
        { title = "Perfect Blue" },
    "#;
    let watched = films.replace("] }", "], completed = true }");
    let shelf = app
        .connect("Shelf", &format!("sources.Films = [{watched}]"))
        .await;
    let diary = app
        .connect(
            "Diary",
            &format!("busy = [0, 1000]\nsources.Films = [{films}]"),
        )
        .await;
    let source = app.source(&shelf, "Films").await;
    let destination = app.source(&diary, "Films").await;

    let scans = format!("/api/v1/sources/{destination}/scans");
    app.post(&scans, &json!(null)).await;
    while app.get(&format!("{scans}/latest")).await.1["status"] == "queued" {
        sleep(Duration::from_millis(50)).await;
    }
    sleep(Duration::from_millis(200)).await;
    app.post(
        "/api/v1/sync/runs",
        &json!({ "source": source, "destination": destination }),
    )
    .await;

    app.scanned(&destination).await;
    let (_, page) = app
        .get(&format!("/api/v1/sources/{destination}/items"))
        .await;
    assert!(is_completed(&page["items"][0]));
}

#[tokio::test]
async fn unknown_libraries_are_not_found() {
    let app = App::start().await;
    let source = "/api/v1/sources/00000000-0000-0000-0000-000000000000";
    for path in ["", "/items", "/scans/latest"] {
        let (status, body) = app.get(&format!("{source}{path}")).await;
        assert_eq!((status, &body["code"]), (404, &json!("source_not_found")));
    }
}
