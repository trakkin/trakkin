use serde_json::json;
use sqlx::PgPool;
use tempfile::TempDir;
use trakkin::storage::database::DatabaseRuntime;
use uuid::Uuid;

use super::database::prepared_directory;

pub const PROVIDER: &str = "00000000-0000-0000-0000-0000000000ff/fixture";
pub const SOURCE: Uuid = Uuid::from_u128(3);
pub const DESTINATION: Uuid = Uuid::from_u128(13);

pub type Chip<'a> = (&'a str, &'a str, &'a [&'a str]);

pub fn filter_query(mode: &str, chips: &[Chip]) -> String {
    let filters: Vec<_> = chips
        .iter()
        .map(|(field, op, values)| json!({ "field": field, "op": op, "values": values }))
        .collect();
    json!({ "match": mode, "filters": filters }).to_string()
}

pub async fn seeded_database() -> (TempDir, DatabaseRuntime) {
    let directory = prepared_directory().await;
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    seed(&database.pool()).await;
    (directory, database)
}

pub async fn seed(pool: &PgPool) {
    let provider_source = Uuid::from_u128(0xff);
    sqlx::query(
        "INSERT INTO provider_sources (id, repository_url, trusted_at)
VALUES ($1, 'https://fixture.invalid/providers', CURRENT_TIMESTAMP)
",
    )
    .bind(provider_source)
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
) VALUES (
    $3, $1, '0.0.0', 'linux/amd64', $4, $4, '{}', FALSE, CURRENT_TIMESTAMP
)
",
    )
    .bind(PROVIDER)
    .bind(provider_source)
    .bind(Uuid::new_v4())
    .bind(format!("sha256:{}", "a".repeat(64)))
    .execute(pool)
    .await
    .unwrap();
    for source in [SOURCE, DESTINATION] {
        seed_source(pool, source).await;
    }
}

pub async fn seed_source(pool: &PgPool, source: Uuid) {
    let connection = connection_id(source);
    let account = account_id(source);
    sqlx::query(
        "INSERT INTO connections (
    id, user_id, provider_id, display_name, status, created_at, updated_at
) VALUES (
    $1, $2, $3, 'Fixture', 'ready', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP
)
",
    )
    .bind(connection)
    .bind(trakkin::models::auth::OWNER_ID)
    .bind(PROVIDER)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO accounts (
    id,
    connection_id,
    provider_key_namespace,
    provider_key_value,
    display_name,
    first_seen_at,
    last_seen_at
) VALUES (
    $1,
    $2,
    'fixture',
    $3,
    'Account',
    current_timestamp,
    current_timestamp
)
",
    )
    .bind(account)
    .bind(connection)
    .bind(account.to_string())
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO sources (
    id,
    connection_id,
    account_id,
    provider_key_namespace,
    provider_key_value,
    display_name,
    kind_namespace,
    kind_name,
    availability,
    included,
    first_seen_at,
    last_seen_at
) VALUES (
    $1,
    $2,
    $3,
    'fixture',
    $4,
    'Source',
    'fixture',
    'library',
    'available',
    TRUE,
    current_timestamp,
    current_timestamp
)
",
    )
    .bind(source)
    .bind(connection)
    .bind(account)
    .bind(source.to_string())
    .execute(pool)
    .await
    .unwrap();
}

pub const fn account_id(source: Uuid) -> Uuid {
    Uuid::from_u128(source.as_u128() - 1)
}

pub const fn connection_id(source: Uuid) -> Uuid {
    Uuid::from_u128(source.as_u128() - 2)
}
