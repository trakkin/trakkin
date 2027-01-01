use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use trakkin::models::providers::ProviderLaunchTarget;
use uuid::Uuid;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn platform() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "linux/arm64",
        _ => "linux/amd64",
    }
}

fn digest(binary: &[u8]) -> String {
    format!("sha256:{}", hex::encode(Sha256::digest(binary)))
}

pub fn metadata(key: &str) -> Value {
    json!({
        "schema": trakkin_provider_release::PROVIDER_SCHEMA,
        "id": key,
        "name": "Fixture",
        "version": VERSION,
        "platforms": [platform()],
        "protocol": trakkin_provider_sdk::PROTOCOL_VERSION.to_string(),
    })
}

pub async fn seed_source(pool: &PgPool, source: Uuid) {
    sqlx::query(
        r#"
INSERT INTO provider_sources (id, repository_url, trusted_at)
VALUES ($1, $2, current_timestamp)
"#,
    )
    .bind(source)
    .bind(format!("https://registry.example/{source}"))
    .execute(pool)
    .await
    .unwrap();
}

/// Records a trusted source and its installed provider, without the file, and returns the
/// installation.
pub async fn seed(pool: &PgPool, source: Uuid, key: &str, binary: &[u8]) -> Uuid {
    seed_source(pool, source).await;
    let artifact = Uuid::new_v4();
    sqlx::query(
        r#"
WITH provider AS (
    INSERT INTO providers (
        provider_id, source_id, artifact_id, update_policy, updated_at
    ) VALUES ($1, $2, $3, 'manual', current_timestamp)
)

INSERT INTO provider_installations (
    artifact_id, provider_id, version, platform, index_digest, binary_digest,
    metadata, automatic, installed_at
) VALUES ($3, $1, $4, $5, $6, $6, $7, FALSE, current_timestamp)
"#,
    )
    .bind(format!("{source}/{key}"))
    .bind(source)
    .bind(artifact)
    .bind(VERSION)
    .bind(platform())
    .bind(digest(binary))
    .bind(metadata(key))
    .execute(pool)
    .await
    .unwrap();
    artifact
}

/// Records another release of an installed provider and returns its installation.
pub async fn seed_release(pool: &PgPool, installed: Uuid, version: &str, binary: &[u8]) -> Uuid {
    sqlx::query_scalar(
        r#"
INSERT INTO provider_installations (
    artifact_id, provider_id, version, platform, index_digest, binary_digest,
    metadata, automatic, installed_at
)
SELECT
    gen_random_uuid() AS artifact_id, provider_id, $2 AS version, platform,
    $3 AS index_digest, $3 AS binary_digest, metadata, automatic, installed_at
FROM provider_installations
WHERE artifact_id = $1
RETURNING artifact_id
"#,
    )
    .bind(installed)
    .bind(version)
    .bind(digest(binary))
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Installs a program that is started from `directory` under the name of the provider.
pub async fn seed_executable(
    pool: &PgPool,
    directory: &Path,
    key: &str,
    binary: PathBuf,
) -> ProviderLaunchTarget {
    let source = Uuid::new_v4();
    let artifact_id = seed(pool, source, key, b"").await;
    let executable = directory.join(key);
    std::os::unix::fs::symlink(binary, &executable).unwrap();
    ProviderLaunchTarget {
        provider_id: format!("{source}/{key}"),
        published_id: key.into(),
        version: VERSION.into(),
        artifact_id,
        executable,
        working_directory: directory.to_owned(),
    }
}
