use std::path::Path;

use sqlx::PgPool;
use trakkin::models::providers::ProviderLaunchTarget;
use uuid::Uuid;

pub async fn seed_provider(
    pool: &PgPool,
    directory: &Path,
    key: &str,
    name: &str,
) -> ProviderLaunchTarget {
    seed_provider_from(
        pool,
        directory,
        key,
        name,
        &std::env::current_exe().unwrap(),
    )
    .await
}

pub async fn seed_provider_from(
    pool: &PgPool,
    directory: &Path,
    key: &str,
    name: &str,
    binary: &Path,
) -> ProviderLaunchTarget {
    let source = Uuid::new_v4();
    let artifact = Uuid::new_v4();
    let provider = format!("{source}/{key}");
    let version = env!("CARGO_PKG_VERSION");
    let executable = directory.join(name);
    std::os::unix::fs::symlink(binary, &executable).unwrap();
    sqlx::query(
        "INSERT INTO provider_sources (id, repository_url, trusted_at)
VALUES ($1, $2, CURRENT_TIMESTAMP)
",
    )
    .bind(source)
    .bind(format!("https://fixture.invalid/{key}"))
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "WITH provider AS (
    INSERT INTO providers (
        provider_id, source_id, artifact_id, update_policy, updated_at
    ) VALUES ($1, $2, $3, 'manual', CURRENT_TIMESTAMP)
)

INSERT INTO provider_installations (
    artifact_id, provider_id, version, platform, index_digest, binary_digest,
    metadata, automatic, installed_at
) VALUES ($3, $1, $4, $5, $6, $6, '{}', FALSE, CURRENT_TIMESTAMP)
",
    )
    .bind(&provider)
    .bind(source)
    .bind(artifact)
    .bind(version)
    .bind(if cfg!(target_arch = "aarch64") {
        "linux/arm64"
    } else {
        "linux/amd64"
    })
    .bind(format!("sha256:{}", "a".repeat(64)))
    .execute(pool)
    .await
    .unwrap();
    ProviderLaunchTarget {
        provider_id: provider,
        published_id: key.into(),
        version: version.into(),
        artifact_id: artifact,
        executable,
        working_directory: directory.to_owned(),
    }
}
