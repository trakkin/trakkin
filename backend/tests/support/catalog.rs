use sqlx::PgPool;
use tempfile::TempDir;
use trakkin::storage::database::DatabaseRuntime;
use uuid::Uuid;

pub const SOURCE: Uuid = Uuid::from_u128(3);
pub const DESTINATION: Uuid = Uuid::from_u128(13);

pub async fn seeded_database() -> (TempDir, DatabaseRuntime) {
    let directory = tempfile::tempdir().unwrap();
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    seed(&database.pool()).await;
    (directory, database)
}

pub async fn seed(pool: &PgPool) {
    let artifact = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO provider_installations (
    artifact_id,
    provider_id,
    source_id,
    version,
    index_digest,
    binary_digest,
    metadata
) VALUES ($1, 'fixture', $2, '0.0.0', 'fixture', 'fixture', '{}')
",
    )
    .bind(artifact)
    .bind(Uuid::new_v4())
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO provider_deployments (provider_id, artifact_id) VALUES (
    'fixture', $1
)
",
    )
    .bind(artifact)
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
    $1, $2, 'fixture', 'Fixture', 'ready', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP
)
",
    )
    .bind(connection)
    .bind(trakkin::models::auth::OWNER_ID)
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
    capabilities,
    capability_revision,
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
    '{}',
    1,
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
