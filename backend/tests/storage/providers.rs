#![cfg(feature = "embedded-database")]

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use serde_json::json;
use sha2::{Digest, Sha256};
use tempfile::tempdir;
use time::OffsetDateTime;
use trakkin::{
    adapters::sessions::ProcessSessionRegistry,
    error::ApplicationErrorCode,
    models::{
        auth::OWNER_ID,
        providers::{
            ChangeProviderSourceTrust, ChangeProviderUpdatePolicy, ProviderLaunchResolver,
            ProviderRegistryApi, ProviderUpdatePolicy, RemoveProvider, RemoveProviderSource,
        },
    },
    services::{
        connections::{MarkAuthenticationCancelled, SaveAuthenticationStep},
        providers::{PostgresProviderRegistry, ProbedProviderRegistry},
    },
    storage::{
        connections::{
            ConnectionMasterKey, ConnectionPersistenceError, PostgresConnectionRepository,
        },
        database::DatabaseRuntime,
    },
};
use trakkin_provider_sdk::control::model::{AuthenticationProgress, AuthenticationState};
use uuid::Uuid;

const COMMUNITY_SOURCE_ID: Uuid = Uuid::from_u128(1);

struct SeedProvider<'a> {
    artifact_id: Uuid,
    provider_id: &'a str,
    metadata_provider_id: &'a str,
    source_id: Uuid,
    version: &'a str,
    binary: &'a [u8],
}

#[tokio::test]
async fn active_oci_deployment_fences_authentication_without_publisher_enrollment() {
    let directory = tempdir().unwrap();
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let provider_id = qualified(COMMUNITY_SOURCE_ID, "dev.trakkin.fixture");
    seed_source(&database.pool(), COMMUNITY_SOURCE_ID).await;
    seed_provider(
        &database.pool(),
        &directory.path().join("providers"),
        SeedProvider {
            artifact_id: Uuid::from_u128(111),
            provider_id: &provider_id,
            metadata_provider_id: "dev.trakkin.fixture",
            source_id: COMMUNITY_SOURCE_ID,
            version: "0.0.0",
            binary: b"fixture-provider",
        },
    )
    .await;
    let connection_id = Uuid::from_u128(112);
    sqlx::query(
        "INSERT INTO connections (
    id, user_id, provider_id, display_name, status, created_at, updated_at
) VALUES (
    $1,
    $2,
    $3,
    'Trusted connection',
    'ready',
    clock_timestamp(),
    clock_timestamp()
)
",
    )
    .bind(connection_id)
    .bind(OWNER_ID)
    .bind(&provider_id)
    .execute(&database.pool())
    .await
    .unwrap();
    let first = ProcessSessionRegistry::<()>::for_scope(database.pool());
    let independent = ProcessSessionRegistry::<()>::for_scope(database.pool());
    assert!(
        first
            .active_deployment(&provider_id)
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        independent
            .active_deployment(&provider_id)
            .await
            .unwrap()
            .is_some()
    );
    let status: String = sqlx::query_scalar(
        "SELECT status FROM connections WHERE id = $1
",
    )
    .bind(connection_id)
    .fetch_one(&database.pool())
    .await
    .unwrap();
    assert_eq!(status, "ready");
    assert_eq!(provider_count(&database.pool(), &provider_id).await, 1);
    let deployment = first
        .active_deployment(&provider_id)
        .await
        .unwrap()
        .unwrap();
    let connections =
        PostgresConnectionRepository::new(database.pool(), ConnectionMasterKey::new([7; 32]));
    let mut step = SaveAuthenticationStep {
        expected_deployment: Some(deployment),
        authentication_id: Uuid::new_v4(),
        connection_id,
        method: "fixture/device".into(),
        step: AuthenticationProgress {
            authentication_id: "provider-authentication".into(),
            state: AuthenticationState::Waiting {
                prompt: None,
                retry_after: None,
            },
        },
        expires_at: timestamp(10),
        updated_at: timestamp(1),
    };
    connections
        .save_authentication_step(step.clone())
        .await
        .unwrap();
    sqlx::query(
        "UPDATE provider_deployments SET generation = generation + 1
WHERE provider_id = $1\n",
    )
    .bind(&provider_id)
    .execute(&database.pool())
    .await
    .unwrap();
    step.step.state = AuthenticationState::Completed { accounts: vec![] };
    assert!(matches!(
        connections.save_authentication_step(step.clone()).await,
        Err(ConnectionPersistenceError::ProviderDeploymentChanged)
    ));
    assert!(matches!(
        connections
            .mark_authentication_cancelled(MarkAuthenticationCancelled {
                authentication_id: step.authentication_id,
                connection_id,
                expected_deployment: deployment,
                cancelled_at: timestamp(2),
            })
            .await,
        Err(ConnectionPersistenceError::ProviderDeploymentChanged)
    ));
    assert!(
        connections
            .load_connection(connection_id)
            .await
            .unwrap()
            .unwrap()
            .secrets
            .is_empty()
    );
    assert!(
        connections
            .load_authentication_session(step.authentication_id)
            .await
            .unwrap()
            .unwrap()
            .active
    );
    first.stop_dispatch();
    assert!(
        !first
            .active_deployment(&provider_id)
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        independent
            .active_deployment(&provider_id)
            .await
            .unwrap()
            .is_some()
    );
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn revoked_sources_fence_runtime_instances_without_removing_installed_data() {
    let directory = tempdir().unwrap();
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let provider_id = qualified(COMMUNITY_SOURCE_ID, "dev.trakkin.fixture");
    seed_source(&database.pool(), COMMUNITY_SOURCE_ID).await;
    seed_provider(
        &database.pool(),
        &directory.path().join("providers"),
        SeedProvider {
            artifact_id: Uuid::from_u128(121),
            provider_id: &provider_id,
            metadata_provider_id: "dev.trakkin.fixture",
            source_id: COMMUNITY_SOURCE_ID,
            version: "0.0.0",
            binary: b"fixture-provider",
        },
    )
    .await;
    let connection_id = Uuid::from_u128(122);
    sqlx::query(
        "INSERT INTO connections (
    id, user_id, provider_id, display_name, status, created_at, updated_at
) VALUES (
    $1,
    $2,
    $3,
    'Retained connection',
    'ready',
    clock_timestamp(),
    clock_timestamp()
)
",
    )
    .bind(connection_id)
    .bind(OWNER_ID)
    .bind(&provider_id)
    .execute(&database.pool())
    .await
    .unwrap();
    let registry = PostgresProviderRegistry::new(
        database.pool(),
        directory.path().join("providers"),
        directory.path().join("runtime"),
    );
    let management = ProbedProviderRegistry::new(registry.clone());
    let first = ProcessSessionRegistry::<()>::for_scope(database.pool());
    let independent = ProcessSessionRegistry::<()>::for_scope(database.pool());
    assert!(
        first
            .active_deployment(&provider_id)
            .await
            .unwrap()
            .is_some()
    );
    let source = management
        .change_provider_source_trust(ChangeProviderSourceTrust {
            source_id: COMMUNITY_SOURCE_ID,
            trusted: false,
            changed_at: timestamp(2),
        })
        .await
        .unwrap();
    assert_eq!(source.revoked_at, Some(timestamp(2)));
    assert!(
        !first
            .active_deployment(&provider_id)
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        !independent
            .active_deployment(&provider_id)
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(provider_count(&database.pool(), &provider_id).await, 1);
    assert!(
        artifact_directory(&directory.path().join("providers"), Uuid::from_u128(121))
            .join("provider")
            .is_file()
    );
    assert!(registry.resolve_provider(&provider_id).await.is_err());
    let remote = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::path("/v2/"))
        .respond_with(wiremock::ResponseTemplate::new(200))
        .mount(&remote)
        .await;
    wiremock::Mock::given(wiremock::matchers::path("/v2/providers/tags/list"))
        .respond_with(
            wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "name": "providers", "tags": ["dev.trakkin.fixture_v0.0.1"]
            })),
        )
        .mount(&remote)
        .await;
    sqlx::query("UPDATE provider_sources SET repository_url = $1 WHERE id = $2")
        .bind(format!("{}/providers", remote.uri()))
        .bind(COMMUNITY_SOURCE_ID)
        .execute(&database.pool())
        .await
        .unwrap();
    let listed = management
        .refresh_provider_source(trakkin::models::providers::RefreshProviderSource {
            source_id: COMMUNITY_SOURCE_ID,
            checked_at: timestamp(3),
        })
        .await
        .unwrap();
    assert_eq!(listed.available_providers[0].provider_id, provider_id);
    assert!(registry.resolve_provider(&provider_id).await.is_err());
    assert_eq!(
        management
            .list_provider_sources()
            .await
            .unwrap()
            .into_iter()
            .find(|source| source.id == COMMUNITY_SOURCE_ID)
            .unwrap()
            .revoked_at,
        Some(timestamp(2))
    );
    let status: String = sqlx::query_scalar(
        "SELECT status FROM connections WHERE id = $1
",
    )
    .bind(connection_id)
    .fetch_one(&database.pool())
    .await
    .unwrap();
    assert_eq!(status, "ready");
    let source = management
        .change_provider_source_trust(ChangeProviderSourceTrust {
            source_id: COMMUNITY_SOURCE_ID,
            trusted: true,
            changed_at: timestamp(4),
        })
        .await
        .unwrap();
    assert!(source.revoked_at.is_none());
    assert!(
        first
            .active_deployment(&provider_id)
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        independent
            .active_deployment(&provider_id)
            .await
            .unwrap()
            .is_some()
    );
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn reconciliation_preserves_selected_releases_and_blocks_missing_or_invalid_bytes() {
    let directory = tempdir().expect("temporary directory");
    let database = DatabaseRuntime::start(directory.path())
        .await
        .expect("database starts");
    let persistent_root = directory.path().join("providers");
    let runtime_root = directory.path().join("runtime");
    let valid_artifact_id = Uuid::from_u128(10);
    let missing_artifact_id = Uuid::from_u128(11);
    let mismatched_artifact_id = Uuid::from_u128(12);
    let orphan_artifact_id = Uuid::from_u128(13);
    let retained_artifact_id = Uuid::from_u128(14);
    let valid_source_id = Uuid::from_u128(101);
    let missing_source_id = Uuid::from_u128(102);
    let mismatched_source_id = Uuid::from_u128(103);

    seed_source(&database.pool(), valid_source_id).await;
    seed_source(&database.pool(), missing_source_id).await;
    seed_source(&database.pool(), mismatched_source_id).await;

    seed_provider(
        &database.pool(),
        &persistent_root,
        SeedProvider {
            artifact_id: valid_artifact_id,
            provider_id: &qualified(valid_source_id, "dev.trakkin.valid"),
            metadata_provider_id: "dev.trakkin.valid",
            source_id: valid_source_id,
            version: "1.0.0",
            binary: b"valid-provider",
        },
    )
    .await;
    write_executable(
        &artifact_directory(&persistent_root, retained_artifact_id).join("provider"),
        b"previous-valid-provider",
    )
    .await;
    sqlx::query(
        "INSERT INTO provider_installations (
    artifact_id,
    provider_id,
    source_id,
    version,
    index_digest,
    binary_digest,
    metadata
) SELECT
    $1 AS artifact_id, provider_id, source_id, version, index_digest,
    $2 AS binary_digest,
    metadata
FROM providers WHERE provider_id = $3
",
    )
    .bind(retained_artifact_id)
    .bind(digest(b"previous-valid-provider"))
    .bind(qualified(valid_source_id, "dev.trakkin.valid"))
    .execute(&database.pool())
    .await
    .unwrap();
    seed_provider(
        &database.pool(),
        &persistent_root,
        SeedProvider {
            artifact_id: missing_artifact_id,
            provider_id: &qualified(missing_source_id, "dev.trakkin.missing"),
            metadata_provider_id: "dev.trakkin.missing",
            source_id: missing_source_id,
            version: "1.0.0",
            binary: b"missing-provider",
        },
    )
    .await;
    tokio::fs::remove_dir_all(artifact_directory(&persistent_root, missing_artifact_id))
        .await
        .expect("missing artifact is removed");
    seed_provider(
        &database.pool(),
        &persistent_root,
        SeedProvider {
            artifact_id: mismatched_artifact_id,
            provider_id: &qualified(mismatched_source_id, "dev.trakkin.mismatched"),
            metadata_provider_id: "dev.trakkin.someone-else",
            source_id: mismatched_source_id,
            version: "1.0.0",
            binary: b"mismatched-provider",
        },
    )
    .await;
    write_executable(
        &artifact_directory(&persistent_root, orphan_artifact_id).join("provider"),
        b"orphan-provider",
    )
    .await;
    tokio::fs::create_dir_all(persistent_root.join("staging/interrupted"))
        .await
        .expect("staging state exists");
    tokio::fs::create_dir_all(runtime_root.join("executables/stale"))
        .await
        .expect("runtime state exists");
    tokio::fs::write(runtime_root.join("keep"), b"unmanaged data")
        .await
        .unwrap();

    let registry = PostgresProviderRegistry::new(database.pool(), &persistent_root, &runtime_root);
    registry
        .reconcile()
        .await
        .expect("provider state reconciles");

    assert_eq!(
        provider_count(
            &database.pool(),
            &qualified(valid_source_id, "dev.trakkin.valid")
        )
        .await,
        1
    );
    assert_eq!(
        provider_count(
            &database.pool(),
            &qualified(missing_source_id, "dev.trakkin.missing")
        )
        .await,
        1
    );
    assert_eq!(
        provider_count(
            &database.pool(),
            &qualified(mismatched_source_id, "dev.trakkin.mismatched")
        )
        .await,
        1
    );
    assert!(
        tokio::fs::try_exists(artifact_directory(&persistent_root, valid_artifact_id))
            .await
            .expect("valid artifact path")
    );
    assert!(
        !tokio::fs::try_exists(artifact_directory(&persistent_root, orphan_artifact_id))
            .await
            .expect("orphan artifact path")
    );
    assert!(
        tokio::fs::try_exists(artifact_directory(&persistent_root, retained_artifact_id))
            .await
            .expect("retained artifact path")
    );
    assert_eq!(
        tokio::fs::read(
            artifact_directory(&persistent_root, mismatched_artifact_id).join("provider")
        )
        .await
        .unwrap(),
        b"mismatched-provider"
    );
    assert_directory_empty(&persistent_root.join("staging")).await;
    assert_directory_empty(&runtime_root.join("executables")).await;
    assert_eq!(
        tokio::fs::read(runtime_root.join("keep")).await.unwrap(),
        b"unmanaged data"
    );

    let resolved = registry
        .resolve_provider(&qualified(valid_source_id, "dev.trakkin.valid"))
        .await
        .expect("valid provider resolves");
    assert_eq!(resolved.artifact_id, valid_artifact_id);
    assert!(resolved.executable.is_file());
    for identity in [
        qualified(missing_source_id, "dev.trakkin.missing"),
        qualified(mismatched_source_id, "dev.trakkin.mismatched"),
    ] {
        assert!(registry.resolve_provider(&identity).await.is_err());
        let error: Option<String> = sqlx::query_scalar(
            "SELECT last_update_error FROM providers WHERE provider_id = $1
",
        )
        .bind(&identity)
        .fetch_one(&database.pool())
        .await
        .unwrap();
        assert_eq!(
            error.as_deref(),
            Some("Installed artifact is missing or invalid; restore the exact selected release")
        );
    }
    write_executable(
        &artifact_directory(&persistent_root, missing_artifact_id).join("provider"),
        b"missing-provider",
    )
    .await;
    registry.reconcile().await.unwrap();
    let restored = registry
        .resolve_provider(&qualified(missing_source_id, "dev.trakkin.missing"))
        .await
        .expect("exact selected bytes restore the same installation");
    assert_eq!(restored.artifact_id, missing_artifact_id);
    let error: Option<String> = sqlx::query_scalar(
        "SELECT last_update_error FROM providers WHERE provider_id = $1
",
    )
    .bind(qualified(missing_source_id, "dev.trakkin.missing"))
    .fetch_one(&database.pool())
    .await
    .unwrap();
    assert!(error.is_none());
    let selected: Vec<(String, Uuid, String)> = sqlx::query_as(
        "SELECT provider_id, artifact_id, binary_digest
FROM providers
ORDER BY provider_id
",
    )
    .fetch_all(&database.pool())
    .await
    .unwrap();
    let history: Vec<(String, i64, Uuid, String)> = sqlx::query_as(
        "SELECT provider_id, generation, artifact_id, selection_kind
FROM provider_activation_history
ORDER BY provider_id, generation
",
    )
    .fetch_all(&database.pool())
    .await
    .unwrap();
    database.shutdown().await.expect("database shuts down");
    std::fs::write(directory.path().join("master.key"), [7; 32]).unwrap();
    tokio::fs::remove_dir_all(artifact_directory(&persistent_root, missing_artifact_id))
        .await
        .unwrap();
    let output = tempdir().unwrap();
    let archive = output.path().join("backup.tar");
    trakkin::runtime::backup::create(directory.path(), &archive).unwrap();
    let restored = output.path().join("restored");
    trakkin::runtime::backup::restore(&archive, &restored).unwrap();
    let database = DatabaseRuntime::start(&restored).await.unwrap();
    let registry = PostgresProviderRegistry::new(
        database.pool(),
        restored.join("providers"),
        restored.join("runtime"),
    );
    registry.reconcile().await.unwrap();
    assert_eq!(
        sqlx::query_as::<_, (String, Uuid, String)>(
            "SELECT provider_id, artifact_id, binary_digest
FROM providers
ORDER BY provider_id
"
        )
        .fetch_all(&database.pool())
        .await
        .unwrap(),
        selected
    );
    assert_eq!(
        sqlx::query_as::<_, (String, i64, Uuid, String)>(
            "SELECT provider_id, generation, artifact_id, selection_kind
FROM provider_activation_history
ORDER BY provider_id, generation
"
        )
        .fetch_all(&database.pool())
        .await
        .unwrap(),
        history
    );
    let valid = registry
        .resolve_provider(&qualified(valid_source_id, "dev.trakkin.valid"))
        .await
        .unwrap();
    assert_eq!(valid.artifact_id, valid_artifact_id);
    assert!(valid.executable.starts_with(&restored));
    assert!(
        artifact_directory(&restored.join("providers"), retained_artifact_id)
            .join("provider")
            .is_file()
    );
    assert!(
        registry
            .resolve_provider(&qualified(missing_source_id, "dev.trakkin.missing"))
            .await
            .is_err()
    );
    write_executable(
        &artifact_directory(&restored.join("providers"), missing_artifact_id).join("provider"),
        b"missing-provider",
    )
    .await;
    registry.reconcile().await.unwrap();
    assert_eq!(
        registry
            .resolve_provider(&qualified(missing_source_id, "dev.trakkin.missing"))
            .await
            .unwrap()
            .artifact_id,
        missing_artifact_id
    );
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn provider_identity_is_unique_and_one_source_hosts_multiple_providers() {
    let directory = tempdir().expect("temporary directory");
    let database = DatabaseRuntime::start(directory.path())
        .await
        .expect("database starts");
    let persistent_root = directory.path().join("providers");
    let provider_id = qualified(COMMUNITY_SOURCE_ID, "dev.trakkin.fixture");
    seed_source(&database.pool(), COMMUNITY_SOURCE_ID).await;
    seed_provider(
        &database.pool(),
        &persistent_root,
        SeedProvider {
            artifact_id: Uuid::from_u128(20),
            provider_id: &provider_id,
            metadata_provider_id: "dev.trakkin.fixture",
            source_id: COMMUNITY_SOURCE_ID,
            version: "1.0.0",
            binary: b"fixture-provider",
        },
    )
    .await;
    sqlx::query(
        "UPDATE providers
SET
    available_version = '1.1.0',
    available_index_digest
    = 'sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc',
    available_discovered_at = $2
WHERE provider_id = $1
",
    )
    .bind(&provider_id)
    .bind(timestamp(3))
    .execute(&database.pool())
    .await
    .expect("manual update is discovered");

    let duplicate_source_id = Uuid::from_u128(2);
    seed_source(&database.pool(), duplicate_source_id).await;
    sqlx::query(
        "INSERT INTO providers (
    provider_id,
    artifact_id,
    source_id,
    version,
    platform,
    index_digest,
    manifest_digest,
    metadata_digest,
    binary_digest,
    metadata,
    update_policy,
    available_version,
    available_index_digest,
    available_discovered_at,
    last_update_error,
    installed_at,
    updated_at
)
SELECT
    $4 AS provider_id, $2 AS artifact_id, $3 AS source_id, version, platform,
    index_digest, manifest_digest, metadata_digest, binary_digest, metadata,
    update_policy,
    available_version,
    available_index_digest,
    available_discovered_at,
    last_update_error, installed_at, updated_at
FROM providers WHERE provider_id = $1
",
    )
    .bind(&provider_id)
    .bind(Uuid::from_u128(21))
    .bind(duplicate_source_id)
    .bind(qualified(duplicate_source_id, "dev.trakkin.fixture"))
    .execute(&database.pool())
    .await
    .expect("a same-named provider from another source remains independent");
    let duplicate_identity = sqlx::query(
        "INSERT INTO providers (
    provider_id,
    artifact_id,
    source_id,
    version,
    platform,
    index_digest,
    manifest_digest,
    metadata_digest,
    binary_digest,
    metadata,
    update_policy,
    available_version,
    available_index_digest,
    available_discovered_at,
    last_update_error,
    installed_at,
    updated_at
) SELECT
    provider_id, $2 AS artifact_id, source_id, version, platform,
    index_digest, manifest_digest, metadata_digest, binary_digest, metadata,
    update_policy,
    available_version,
    available_index_digest,
    available_discovered_at,
    last_update_error,
    installed_at, updated_at
FROM providers WHERE provider_id = $1
",
    )
    .bind(&provider_id)
    .bind(Uuid::from_u128(23))
    .execute(&database.pool())
    .await
    .expect_err("the same source-qualified provider cannot be installed twice");
    assert_database_code(&duplicate_identity, "23505");

    sqlx::query(
        "INSERT INTO providers (
    provider_id,
    artifact_id,
    source_id,
    version,
    platform,
    index_digest,
    manifest_digest,
    metadata_digest,
    binary_digest,
    metadata,
    update_policy,
    available_version,
    available_index_digest,
    available_discovered_at,
    last_update_error,
    installed_at,
    updated_at
)
SELECT
    source_id::text || '/dev.trakkin.fixture-copy' AS provider_id,
    $2 AS artifact_id,
    source_id,
    version,
    platform,
    index_digest, manifest_digest, metadata_digest, binary_digest,
    jsonb_set(
        metadata, '{id}', to_jsonb('dev.trakkin.fixture-copy'::text)
    ) AS metadata,
    update_policy,
    available_version,
    available_index_digest,
    available_discovered_at,
    last_update_error, installed_at, updated_at
FROM providers WHERE provider_id = $1
",
    )
    .bind(&provider_id)
    .bind(Uuid::from_u128(22))
    .execute(&database.pool())
    .await
    .expect("one source can represent multiple installed providers");
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM providers WHERE source_id = $1
"
        )
        .bind(COMMUNITY_SOURCE_ID)
        .fetch_one(&database.pool())
        .await
        .expect("source provider count"),
        2
    );

    let registry = PostgresProviderRegistry::new(
        database.pool(),
        &persistent_root,
        directory.path().join("runtime"),
    );
    let management = ProbedProviderRegistry::new(registry);
    let providers = management
        .list_providers()
        .await
        .expect("providers are listed");
    let provider = providers.first().expect("installed provider");
    assert_eq!(provider.update_policy, ProviderUpdatePolicy::Manual);
    assert_eq!(
        provider
            .available_update
            .as_ref()
            .map(|update| update.version.as_str()),
        Some("1.1.0")
    );
    assert_eq!(
        provider
            .available_update
            .as_ref()
            .map(|update| update.discovered_at),
        Some(timestamp(3))
    );
    database.shutdown().await.expect("database shuts down");
}

#[tokio::test]
async fn automatic_policy_change_persists_when_pending_update_application_fails() {
    let directory = tempdir().expect("temporary directory");
    let database = DatabaseRuntime::start(directory.path())
        .await
        .expect("database starts");
    let persistent_root = directory.path().join("providers");
    let provider_id = qualified(COMMUNITY_SOURCE_ID, "dev.trakkin.policy");
    seed_source(&database.pool(), COMMUNITY_SOURCE_ID).await;
    seed_provider(
        &database.pool(),
        &persistent_root,
        SeedProvider {
            artifact_id: Uuid::from_u128(25),
            provider_id: &provider_id,
            metadata_provider_id: "dev.trakkin.policy",
            source_id: COMMUNITY_SOURCE_ID,
            version: "1.0.0",
            binary: b"policy-provider",
        },
    )
    .await;
    sqlx::query(
        "UPDATE providers
SET
    available_version = '0.9.0',
    available_index_digest
    = 'sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc',
    available_discovered_at = $2
WHERE provider_id = $1
",
    )
    .bind(&provider_id)
    .bind(timestamp(2))
    .execute(&database.pool())
    .await
    .expect("pending update is seeded");
    let registry = PostgresProviderRegistry::new(
        database.pool(),
        &persistent_root,
        directory.path().join("runtime"),
    );
    let management = ProbedProviderRegistry::new(registry);

    let automatic = || {
        management.change_provider_update_policy(ChangeProviderUpdatePolicy {
            provider_id: provider_id.to_owned(),
            update_policy: ProviderUpdatePolicy::Automatic,
            updated_at: timestamp(3),
        })
    };
    let rejected = automatic().await.unwrap_err();
    assert_eq!(rejected.code, ApplicationErrorCode::ProviderConflict);
    assert_eq!(
        management.list_providers().await.unwrap()[0].update_policy,
        ProviderUpdatePolicy::Manual
    );
    sqlx::query(
        "INSERT INTO provider_release_decisions (
    artifact_id, provider_id, repository_url, version, platform, index_digest,
    manifest_digest, metadata_digest, binary_digest, authority, publisher,
    bundle_digest
)
SELECT
    p.artifact_id, p.provider_id, s.repository_url, p.version, p.platform,
    p.index_digest, p.manifest_digest, p.metadata_digest, p.binary_digest,
    'manual' AS authority, 'fixture' AS publisher, $2 AS bundle_digest
FROM providers AS p
INNER JOIN provider_sources AS s ON s.id = p.source_id
WHERE p.provider_id = $1",
    )
    .bind(&provider_id)
    .bind(digest(b"bundle"))
    .execute(&database.pool())
    .await
    .unwrap();
    let unconfigured = automatic().await.unwrap_err();
    assert_eq!(unconfigured.code, ApplicationErrorCode::ProviderConflict);
    sqlx::query("UPDATE provider_sources SET publisher = $1 WHERE id = $2")
        .bind(serde_json::json!({
            "method": "keyless",
            "issuer": "https://issuer.example",
            "identities": ["https://publisher.example/release"]
        }))
        .bind(COMMUNITY_SOURCE_ID)
        .execute(&database.pool())
        .await
        .unwrap();
    let provider = automatic()
        .await
        .expect("policy change remains successful when automatic update fails");

    assert_eq!(provider.update_policy, ProviderUpdatePolicy::Automatic);
    assert_eq!(
        provider
            .available_update
            .as_ref()
            .map(|update| update.version.as_str()),
        Some("0.9.0")
    );
    assert!(
        provider
            .last_update_error
            .as_deref()
            .is_some_and(|error| error.contains("older"))
    );
    database.shutdown().await.expect("database shuts down");
}

#[tokio::test]
async fn source_removal_is_blocked_until_its_provider_is_removed() {
    let directory = tempdir().expect("temporary directory");
    let database = DatabaseRuntime::start(directory.path())
        .await
        .expect("database starts");
    let persistent_root = directory.path().join("providers");
    let source_id = Uuid::from_u128(30);
    seed_source(&database.pool(), source_id).await;
    seed_provider(
        &database.pool(),
        &persistent_root,
        SeedProvider {
            artifact_id: Uuid::from_u128(31),
            provider_id: &qualified(source_id, "dev.example.fixture"),
            metadata_provider_id: "dev.example.fixture",
            source_id,
            version: "1.0.0",
            binary: b"fixture-provider",
        },
    )
    .await;
    let registry = PostgresProviderRegistry::new(
        database.pool(),
        &persistent_root,
        directory.path().join("runtime"),
    );
    let management = ProbedProviderRegistry::new(registry);

    let error = management
        .remove_provider_source(RemoveProviderSource { source_id })
        .await
        .expect_err("source in use is protected");
    assert_eq!(
        error.code,
        ApplicationErrorCode::ProviderConflict,
        "{error:?}"
    );
    management
        .remove_provider(RemoveProvider {
            provider_id: qualified(source_id, "dev.example.fixture"),
        })
        .await
        .expect("provider is removed");
    management
        .remove_provider_source(RemoveProviderSource { source_id })
        .await
        .expect("unused source is removed");
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM provider_sources WHERE id = $1
"
        )
        .bind(source_id)
        .fetch_one(&database.pool())
        .await
        .expect("source count"),
        0
    );
    database.shutdown().await.expect("database shuts down");
}

fn qualified(source: Uuid, name: &str) -> String {
    format!("{source}/{name}")
}

async fn seed_provider(pool: &sqlx::PgPool, persistent_root: &Path, seed: SeedProvider<'_>) {
    write_executable(
        &artifact_directory(persistent_root, seed.artifact_id).join("provider"),
        seed.binary,
    )
    .await;
    let platform = host_platform();
    let metadata = json!({
        "schema": trakkin_provider_release::PROVIDER_SCHEMA,
        "protocol": trakkin_provider_sdk::PROTOCOL_VERSION.to_string(),
        "id": seed.metadata_provider_id,
        "name": "Fixture provider",
        "version": seed.version,
        "platforms": [platform],
    });
    sqlx::query(
        "INSERT INTO providers (
    provider_id, artifact_id, source_id, version, platform, index_digest,
    manifest_digest, metadata_digest, binary_digest, metadata, update_policy,
    installed_at, updated_at
) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, 'manual', $11, $11)
",
    )
    .bind(seed.provider_id)
    .bind(seed.artifact_id)
    .bind(seed.source_id)
    .bind(seed.version)
    .bind(platform)
    .bind(digest(b"index"))
    .bind(digest(b"manifest"))
    .bind(digest(b"metadata"))
    .bind(digest(seed.binary))
    .bind(metadata)
    .bind(timestamp(1))
    .execute(pool)
    .await
    .expect("provider is seeded");
    sqlx::query(
        "INSERT INTO provider_installation_authorizations (
        artifact_id,
        provider_id,
        platform,
        index_digest,
        manifest_digest,
        metadata_digest,
        binary_digest,
        metadata
    )
    SELECT
        artifact_id,
        provider_id,
        platform,
        index_digest,
        manifest_digest,
        metadata_digest,
        binary_digest,
        metadata
    FROM providers
    WHERE artifact_id = $1",
    )
    .bind(seed.artifact_id)
    .execute(pool)
    .await
    .unwrap();
}

async fn seed_source(pool: &sqlx::PgPool, source_id: Uuid) {
    let repository_url = format!("https://registry.example/trakkin/providers-{source_id}");
    sqlx::query(
        "INSERT INTO provider_sources (
    id, repository_url, trusted_at
) VALUES ($1, $2, $3)
",
    )
    .bind(source_id)
    .bind(repository_url)
    .bind(timestamp(1))
    .execute(pool)
    .await
    .expect("provider source is seeded");
}

fn artifact_directory(persistent_root: &Path, artifact_id: Uuid) -> std::path::PathBuf {
    persistent_root
        .join("artifacts")
        .join(artifact_id.to_string())
}

fn digest(bytes: &[u8]) -> String {
    format!("sha256:{}", hex::encode(Sha256::digest(bytes)))
}

fn host_platform() -> String {
    let architecture = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    };
    format!("{}/{architecture}", std::env::consts::OS)
}

async fn provider_count(pool: &sqlx::PgPool, provider_id: &str) -> i64 {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM providers WHERE provider_id = $1
",
    )
    .bind(provider_id)
    .fetch_one(pool)
    .await
    .expect("provider count")
}

fn assert_database_code(error: &sqlx::Error, expected: &str) {
    assert_eq!(
        error
            .as_database_error()
            .and_then(sqlx::error::DatabaseError::code)
            .as_deref(),
        Some(expected)
    );
}

async fn write_executable(path: &Path, bytes: &[u8]) {
    tokio::fs::create_dir_all(path.parent().expect("executable parent"))
        .await
        .expect("executable directory");
    tokio::fs::write(path, bytes)
        .await
        .expect("executable is written");
    set_executable(path).await;
}

#[cfg(unix)]
async fn set_executable(path: &Path) {
    tokio::fs::set_permissions(path, std::fs::Permissions::from_mode(0o500))
        .await
        .expect("executable permissions");
}

#[cfg(not(unix))]
async fn set_executable(_path: &Path) {}

async fn assert_directory_empty(path: &Path) {
    let mut entries = tokio::fs::read_dir(path).await.expect("directory exists");
    assert!(
        entries
            .next_entry()
            .await
            .expect("directory can be read")
            .is_none()
    );
}

fn timestamp(second: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(second).expect("valid timestamp")
}
