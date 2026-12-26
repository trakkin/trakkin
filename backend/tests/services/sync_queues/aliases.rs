use super::*;

async fn aliased_destinations() -> Harness {
    let harness = Harness::start().await;
    let pool = harness.database.pool();
    catalog::seed_source(&pool, ALIAS).await;
    sqlx::query("UPDATE sources SET provider_key_value = $2 WHERE id = $1")
        .bind(ALIAS)
        .bind(DESTINATION.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE accounts SET provider_key_value = $2 WHERE id = $1")
        .bind(catalog::account_id(ALIAS))
        .bind(catalog::account_id(DESTINATION).to_string())
        .execute(&pool)
        .await
        .unwrap();
    harness.scan().await;
    let catalog = &harness.service.catalog;
    catalog.store.queue(OWNER_ID, ALIAS).await.unwrap();
    assert!(catalog.scan_next().await.unwrap());
    harness
}

async fn queue_alias(service: &SyncService, target: Uuid) {
    let mut draft = policy(false);
    draft.request.destinations = vec![target];
    let saved = service.save_policy(OWNER_ID, None, draft).await.unwrap();
    service.start(OWNER_ID, saved.id, false).await.unwrap();
    assert!(service.plan_next().await.unwrap());
}

#[tokio::test]
async fn a_native_catalog_cannot_fill_both_roles_via_different_distribution_sources() {
    let harness = Harness::start().await;
    let pool = harness.database.pool();
    for (source, publisher) in [
        (SOURCE, Uuid::from_u128(91)),
        (DESTINATION, Uuid::from_u128(92)),
    ] {
        sqlx::query("UPDATE connections SET provider_id = $2 WHERE id = $1")
            .bind(catalog::connection_id(source))
            .bind(format!("{publisher}/org.example.library"))
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("UPDATE sources SET provider_key_value = 'library:42' WHERE id = $1")
            .bind(source)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("UPDATE accounts SET provider_key_value = 'server:1' WHERE id = $1")
            .bind(catalog::account_id(source))
            .execute(&pool)
            .await
            .unwrap();
    }
    let error = harness
        .service
        .save_policy(OWNER_ID, None, policy(true))
        .await
        .unwrap_err();
    assert!(error.message.contains("same native catalog"), "{error}");
}

#[tokio::test]
async fn a_lock_follows_the_remote_principal_across_credentials() {
    let harness = aliased_destinations().await;
    let service = &harness.service;
    service
        .put_lock(
            OWNER_ID,
            DESTINATION,
            "10",
            trakkin::storage::sync::LockMode::Permanent,
            progress(),
        )
        .await
        .unwrap();
    assert_eq!(service.store.locks(ALIAS, "10").await.unwrap().len(), 1);
    assert!(service.store.locks(SOURCE, "10").await.unwrap().is_empty());
    service
        .store
        .unlock(ALIAS, "10", &progress())
        .await
        .unwrap();
    assert!(
        service
            .store
            .locks(DESTINATION, "10")
            .await
            .unwrap()
            .is_empty()
    );
    harness.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn alias_delivery_leases_exclude_a_second_native_writer() {
    let harness = aliased_destinations().await;
    let service = &harness.service;
    queue_alias(service, DESTINATION).await;
    queue_alias(service, ALIAS).await;
    let store = &service.store;
    let (a, b) = tokio::try_join!(store.claim_delivery(), store.claim_delivery()).unwrap();
    assert_ne!(a.is_some(), b.is_some());
    let lease = a.or(b).unwrap();
    assert!(store.claim_delivery().await.unwrap().is_none());
    sqlx::query("UPDATE sync_deliveries SET expires_at = current_timestamp")
        .execute(&harness.database.pool())
        .await
        .unwrap();
    let next = store.claim_delivery().await.unwrap().unwrap();
    store.release_delivery(&lease).await.unwrap();
    assert!(store.claim_delivery().await.unwrap().is_none());
    assert_eq!(store.claim_writes(&next, 4).await.unwrap().len(), 4);
}

#[tokio::test]
async fn alias_delivery_cannot_replay_an_unresolved_effect() {
    let harness = aliased_destinations().await;
    let service = &harness.service;
    queue_alias(service, DESTINATION).await;
    assert!(service.execute_next().await.unwrap());
    assert!(service.execute_next().await.unwrap());
    queue_alias(service, ALIAS).await;
    let store = &service.store;
    let next = store.claim_delivery().await.unwrap().unwrap();
    assert_eq!(next.source_id, ALIAS);
    let mut unresolved = Vec::new();
    for write in store.claim_writes(&next, 4).await.unwrap() {
        if store.has_unconfirmed_write(&write).await.unwrap() {
            unresolved.push(write.document.item_key.clone());
        }
    }
    assert_eq!(
        unresolved,
        harness.gateway.received_batches.lock().unwrap()[0][1..]
    );
}

#[tokio::test]
async fn alias_delivery_must_not_target_the_same_account_twice() {
    let harness = aliased_destinations().await;
    let mut draft = policy(true);
    draft.request.destinations.push(ALIAS);
    assert!(
        harness
            .service
            .save_policy(OWNER_ID, None, draft)
            .await
            .is_err()
    );
}
