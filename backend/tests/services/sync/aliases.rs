use sqlx::PgPool;

use super::*;

const ALIAS: Uuid = SECOND_DESTINATION;

/// Connects the destination a second time with other credentials.
async fn aliased_destination() -> Harness {
    let harness = Harness::start().await;
    let pool = &harness.database.pool;
    catalog::seed_library(pool, ALIAS).await;
    rename(pool, ALIAS, DESTINATION, catalog::account_id(DESTINATION)).await;
    harness.scan().await;
    sync::scan(&harness.service.catalog, [ALIAS]).await;
    harness
}

async fn rename(pool: &PgPool, library: Uuid, key: Uuid, account: Uuid) {
    sqlx::query("UPDATE sources SET provider_key_value = $2 WHERE id = $1")
        .bind(library)
        .bind(key.to_string())
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("UPDATE accounts SET provider_key_value = $2 WHERE id = $1")
        .bind(catalog::account_id(library))
        .bind(account.to_string())
        .execute(pool)
        .await
        .unwrap();
}

async fn queue(harness: &Harness, destination: Uuid) -> RunDetail {
    let mut draft = policy(false);
    draft.request.destinations = vec![destination];
    let saved = harness.save(draft).await;
    harness.plan(&saved, false).await
}

#[tokio::test]
async fn a_policy_cannot_use_the_same_remote_library_twice() {
    let harness = aliased_destination().await;
    let mut draft = policy(true);
    draft.request.destinations.push(ALIAS);
    let saved = harness.service.save_policy(OWNER_ID, None, draft).await;
    assert!(saved.is_err());

    // The same provider can come from two provider sources.
    let pool = &harness.database.pool;
    for (library, publisher) in [(SOURCE, 91), (DESTINATION, 92)] {
        let publisher = Uuid::from_u128(publisher);
        sqlx::query("UPDATE connections SET provider_id = $2 WHERE id = $1")
            .bind(catalog::connection_id(library))
            .bind(format!("{publisher}/org.example.library"))
            .execute(pool)
            .await
            .unwrap();
        rename(pool, library, SOURCE, SOURCE).await;
    }
    let service = &harness.service;
    let saved = service.save_policy(OWNER_ID, None, policy(true)).await;
    let error = saved.unwrap_err();
    assert!(error.message.contains("same native catalog"), "{error}");
}

#[tokio::test]
async fn two_connections_to_one_library_share_its_locks_and_its_delivery() {
    let harness = aliased_destination().await;
    let service = &harness.service;
    let store = &service.store;
    service
        .put_lock(OWNER_ID, DESTINATION, "10", LockMode::Permanent, progress())
        .await
        .unwrap();
    assert_eq!(store.locks(ALIAS, "10").await.unwrap().len(), 1);
    assert!(store.locks(SOURCE, "10").await.unwrap().is_empty());
    store.unlock(ALIAS, "10", &progress()).await.unwrap();
    assert!(store.locks(DESTINATION, "10").await.unwrap().is_empty());

    queue(&harness, DESTINATION).await;
    queue(&harness, ALIAS).await;
    let (a, b) = tokio::try_join!(store.claim_delivery(), store.claim_delivery()).unwrap();
    assert_ne!(a.is_some(), b.is_some());
    let lease = a.or(b).unwrap();
    assert!(store.claim_delivery().await.unwrap().is_none());
    harness
        .execute("UPDATE sync_deliveries SET expires_at = current_timestamp")
        .await;
    let next = store.claim_delivery().await.unwrap().unwrap();
    store.release_delivery(&lease).await.unwrap();
    assert!(store.claim_delivery().await.unwrap().is_none());
    assert_eq!(store.claim_writes(&next, 4).await.unwrap().len(), 4);
}

#[tokio::test]
async fn an_unconfirmed_change_is_not_sent_again_through_another_connection() {
    let harness = aliased_destination().await;
    let run = queue(&harness, DESTINATION).await;
    harness.deliver(&run).await;
    queue(&harness, ALIAS).await;
    let store = &harness.service.store;
    let next = store.claim_delivery().await.unwrap().unwrap();
    assert_eq!(next.source_id, ALIAS);
    let mut unconfirmed = Vec::new();
    for write in store.claim_writes(&next, 4).await.unwrap() {
        if store.has_unconfirmed_write(&write).await.unwrap() {
            unconfirmed.push(write.document.item_key.clone());
        }
    }
    assert_eq!(unconfirmed, harness.gateway.batches()[0][1..]);
}
