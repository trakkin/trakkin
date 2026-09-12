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
    for source in [SOURCE, DESTINATION] {
        seed_source(pool, source).await;
    }
}

pub async fn seed_source(pool: &PgPool, source: Uuid) {
    let connection = connection_id(source);
    sqlx::query(
        "INSERT INTO connections (
    id, provider_id, display_name, status, created_at, updated_at
) VALUES (
    $1, 'fixture', 'Fixture', 'ready', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP
)
",
    )
    .bind(connection)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO sources (
    id,
    connection_id,
    provider_key_namespace,
    provider_key_value,
    display_name
) VALUES (
    $1,
    $2,
    'fixture',
    $3,
    'Source'
)
",
    )
    .bind(source)
    .bind(connection)
    .bind(source.to_string())
    .execute(pool)
    .await
    .unwrap();
}

pub const fn connection_id(source: Uuid) -> Uuid {
    Uuid::from_u128(source.as_u128() - 2)
}
