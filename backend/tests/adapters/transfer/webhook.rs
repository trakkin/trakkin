use std::sync::Arc;

use serde_json::json;
use trakkin::{
    adapters::{
        provider::library::{Callback, ProcessGateway},
        sessions::ProcessSessionRegistry,
    },
    models::auth::OWNER_ID,
    services::catalog::CatalogService,
    storage::{catalog::CatalogStore, database::DatabaseRuntime},
};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path},
};

use super::{
    Case,
    providers::{PLEX, connect, plex},
};
use crate::support::database::prepared_directory;

fn callback(account: u64) -> Callback {
    let payload = json!({
        "Account": {"id": account}, "Server": {"uuid": "example"},
        "event": "library.new", "Metadata": {"librarySectionID": 1, "ratingKey": "21"}
    });
    Callback {
        media_type: b"multipart/form-data; boundary=example".to_vec(),
        body: format!("--example\r\nContent-Disposition: form-data; name=\"payload\"\r\n\r\n{payload}\r\n--example--\r\n").into_bytes(),
    }
}

#[tokio::test]
#[ignore = "requires the cross-repository Plex fixture"]
async fn plex_callbacks_only_update_the_current_users_included_library() {
    let dir = prepared_directory().await;
    let db = DatabaseRuntime::start(dir.path()).await.unwrap();
    let pool = db.pool();
    let sessions = ProcessSessionRegistry::for_scope(pool.clone());
    let server = MockServer::start().await;
    plex(&server, Case::Reviewed).await;
    for (route, body) in [
        ("/api/v2/user", json!({"id":7,"username":"Member"})),
        (
            "/identity",
            json!({"MediaContainer":{"machineIdentifier":"example"}}),
        ),
        (
            "/api/v2/resources",
            json!([{"name":"Example","provides":"server","clientIdentifier":"example","accessToken":"fixture","owned":false,"connections":[]}]),
        ),
    ] {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&server)
            .await;
    }
    let source = connect(
        &pool,
        dir.path(),
        &sessions,
        PLEX,
        server.uri(),
        "account_token",
    )
    .await;
    let catalog = CatalogService {
        store: CatalogStore::new(pool.clone()),
        gateway: Arc::new(ProcessGateway::new(sessions.clone())),
    };
    let target = catalog.store.target(source).await.unwrap();
    let key = catalog
        .store
        .callback_key(OWNER_ID, target.connection)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(catalog.callback(key, callback(8)).await.unwrap(), 403);
    assert!(
        catalog
            .store
            .items(OWNER_ID, &[source])
            .await
            .unwrap()
            .is_empty()
    );
    for _ in 0..2 {
        assert_eq!(catalog.callback(key, callback(7)).await.unwrap(), 204);
    }
    let items = catalog.store.items(OWNER_ID, &[source]).await.unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].1.key, "21");
    assert!(catalog.scan_next().await.unwrap());
    assert!(!catalog.scan_next().await.unwrap());
    assert!(
        catalog
            .store
            .items(OWNER_ID, &[source])
            .await
            .unwrap()
            .len()
            > 1
    );
    sqlx::query("UPDATE sources SET included = FALSE WHERE id = $1")
        .bind(source)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(catalog.callback(key, callback(7)).await.unwrap(), 404);
    assert!(
        catalog.gateway.describe(&target).await.is_err(),
        "excluded library still admitted"
    );
    sqlx::query("UPDATE sources SET included = TRUE WHERE id = $1")
        .bind(source)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE connections SET execution_revision = execution_revision + 1 WHERE id = $1")
        .bind(target.connection)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(catalog.callback(key, callback(7)).await.unwrap(), 404);
    assert!(
        catalog.gateway.describe(&target).await.is_err(),
        "old connection still admitted"
    );
    sessions.retire_all().await.unwrap();
    db.shutdown().await.unwrap();
}
