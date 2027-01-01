use std::sync::atomic::Ordering;

use super::fixtures::{Harness, VERSIONS};
use super::*;
use crate::{
    models::providers::RemoveProviderSource, runtime::dump,
    storage::connections::ConnectionMasterKey,
};

#[tokio::test]
async fn any_release_can_become_active_while_two_copies_stay_on_disk() {
    let harness = Harness::start().await;
    let [oldest, first, second, third] = VERSIONS.map(|version| harness.publish(version));
    let installed = harness.install("1.1.0", &first).await;
    assert_eq!(installed.previous_release, None);
    harness.set_policy(ProviderUpdatePolicy::Automatic).await;
    harness.change("1.2.0", &second).await.unwrap();
    let updated = harness.change("1.3.0", &third).await.unwrap();
    assert_eq!(updated.version, "1.3.0");
    assert_eq!(updated.update_policy, ProviderUpdatePolicy::Automatic);
    assert!(updated.installed_at > installed.installed_at);
    assert_eq!(
        updated.previous_release,
        Some(PreviousProviderRelease {
            version: "1.2.0".into(),
            index_digest: second.clone(),
            compatible: true,
        })
    );
    assert_eq!(harness.copies(), 2);
    assert_eq!(harness.versions().await, ["1.3.0", "1.2.0", "1.1.0"]);
    let repeated = harness.change("1.3.0", &third).await.unwrap_err();
    assert_eq!(repeated.code, ApplicationErrorCode::ProviderConflict);

    harness.releases.offline.store(true, Ordering::SeqCst);
    let unavailable = harness.change("1.1.0", &first).await.unwrap_err();
    assert_eq!(unavailable.code, ApplicationErrorCode::ProviderUnavailable);
    let returned = harness.change("1.2.0", &second).await.unwrap();
    assert_eq!(returned.update_policy, ProviderUpdatePolicy::Manual);
    assert_eq!(returned.previous_release.unwrap().version, "1.3.0");
    let target = harness
        .registry
        .resolve(&harness.provider_id)
        .await
        .unwrap();
    assert_eq!(target.version, "1.2.0");

    harness.releases.offline.store(false, Ordering::SeqCst);
    let never_installed = harness.change("1.0.0", &oldest).await.unwrap();
    assert_eq!(never_installed.version, "1.0.0");
    assert_eq!(harness.copies(), 2);
    assert_eq!(
        harness.versions().await,
        ["1.0.0", "1.2.0", "1.3.0", "1.2.0", "1.1.0"]
    );

    let remove_source = || {
        let source_id = harness.source_id;
        let command = RemoveProviderSource { source_id };
        harness.management.remove_provider_source(command)
    };
    let used = remove_source().await.unwrap_err();
    assert_eq!(used.code, ApplicationErrorCode::ProviderConflict);
    let remove = RemoveProvider {
        provider_id: harness.provider_id.clone(),
    };
    harness.management.remove_provider(remove).await.unwrap();
    assert_eq!(harness.copies(), 0);
    let removed = harness
        .management
        .provider_history(harness.provider_id.clone())
        .await;
    assert_eq!(
        removed.unwrap_err().code,
        ApplicationErrorCode::ProviderNotFound
    );
    remove_source().await.unwrap();
}

#[tokio::test]
async fn rejected_releases_leave_the_installed_one_active() {
    let harness = Harness::start().await;
    let incompatible = harness.releases.publish("1.0.0", "99.0.0", "");
    let installed = harness.publish("1.1.0");
    let newer = harness.publish("1.2.0");
    harness.install("1.1.0", &installed).await;
    assert!(harness.change("1.0.0", &incompatible).await.is_err());
    let mislabelled = harness.change("1.0.0", &newer).await;
    assert!(mislabelled.is_err());
    harness.set_policy(ProviderUpdatePolicy::Pinned).await;
    let pinned = harness.change("1.2.0", &newer).await.unwrap_err();
    assert_eq!(pinned.code, ApplicationErrorCode::ProviderConflict);
    assert_eq!(harness.copies(), 1);
    assert_eq!(harness.versions().await, ["1.1.0"]);
    let current = harness
        .registry
        .provider(&harness.provider_id)
        .await
        .unwrap();
    assert_eq!(current.index_digest, installed);
    assert_eq!(current.last_update_error, None);
}

#[tokio::test]
async fn automatic_updates_install_a_replaced_version_until_the_saved_copy_returns() {
    let harness = Harness::start().await;
    let original = harness.publish("1.1.0");
    harness.install("1.1.0", &original).await;
    harness.set_policy(ProviderUpdatePolicy::Automatic).await;
    assert_eq!(harness.refresh().await.index_digest, original);

    let replacement = harness.rebuild("1.1.0", "rebuilt");
    let updated = harness.refresh().await;
    assert_eq!(updated.index_digest, replacement);
    assert_eq!(updated.update_policy, ProviderUpdatePolicy::Automatic);
    assert_eq!(updated.last_update_error, None);
    assert_eq!(updated.available_update, None);
    assert_eq!(updated.previous_release.unwrap().index_digest, original);

    let returned = harness.change("1.1.0", &original).await.unwrap();
    assert_eq!(returned.update_policy, ProviderUpdatePolicy::Manual);
    let refreshed = harness.refresh().await;
    assert_eq!(refreshed.index_digest, original);
    assert_eq!(
        refreshed.available_update.unwrap().index_digest,
        replacement
    );

    harness.set_policy(ProviderUpdatePolicy::Automatic).await;
    let accepted = harness.change("1.1.0", &replacement).await.unwrap();
    assert_eq!(accepted.update_policy, ProviderUpdatePolicy::Automatic);
    assert_eq!(harness.versions().await, ["1.1.0"; 4]);
}

#[tokio::test]
async fn refreshing_a_source_replaces_unusable_copies_of_the_installed_release() {
    let harness = Harness::start().await;
    let digest = harness.publish("1.0.0");
    harness.install("1.0.0", &digest).await;
    harness.set_policy(ProviderUpdatePolicy::Pinned).await;
    let target = harness
        .registry
        .resolve(&harness.provider_id)
        .await
        .unwrap();
    let moved = harness.rebuild("1.0.0", "rebuilt");
    assert_ne!(moved, digest);

    harness.registry.remove_artifact(target.artifact_id).await;
    harness.registry.reconcile().await.unwrap();
    let missing = harness
        .registry
        .provider(&harness.provider_id)
        .await
        .unwrap();
    assert!(missing.last_update_error.unwrap().contains("missing"));
    assert!(
        harness
            .registry
            .resolve(&harness.provider_id)
            .await
            .is_err()
    );
    let artifacts = &harness.releases.artifacts;
    let deleted = artifacts.lock().unwrap().remove(&digest).unwrap();
    let withdrawn = harness.refresh().await;
    assert!(withdrawn.last_update_error.unwrap().contains("deleted"));

    artifacts.lock().unwrap().insert(digest.clone(), deleted);
    let repaired = harness.refresh().await;
    assert_eq!(repaired.index_digest, digest);
    assert_eq!(repaired.update_policy, ProviderUpdatePolicy::Pinned);
    assert_eq!(repaired.last_update_error, None);
    assert_eq!(harness.versions().await, ["1.0.0"]);
    let resolved = harness
        .registry
        .resolve(&harness.provider_id)
        .await
        .unwrap();
    assert_eq!(resolved.artifact_id, target.artifact_id);

    // A restored dump can come from a computer with another architecture.
    let other = if harness.registry.platform == "linux/amd64" {
        "linux/arm64"
    } else {
        "linux/amd64"
    };
    sqlx::query("UPDATE provider_installations SET platform = $1")
        .bind(other)
        .execute(&harness.database.pool)
        .await
        .unwrap();
    let master_key = ConnectionMasterKey::new([7; 32]);
    dump::secure(&harness.database.pool, &master_key)
        .await
        .unwrap();
    harness.registry.remove_artifact(target.artifact_id).await;
    harness.registry.reconcile().await.unwrap();
    assert!(
        harness
            .registry
            .resolve(&harness.provider_id)
            .await
            .is_err()
    );
    assert_eq!(harness.refresh().await.platform, harness.registry.platform);
    let resolved = harness
        .registry
        .resolve(&harness.provider_id)
        .await
        .unwrap();
    assert_eq!(resolved.artifact_id, target.artifact_id);
}
