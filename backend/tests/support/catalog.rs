use serde_json::json;
use sqlx::PgPool;
use trakkin::models::auth::ADMIN_ID;
use uuid::Uuid;

use super::{connections, database::TestDatabase, providers};

pub const PROVIDER: &str = "00000000-0000-0000-0000-0000000000ff/fixture";
pub const SOURCE: Uuid = Uuid::from_u128(3);
pub const DESTINATION: Uuid = Uuid::from_u128(13);

pub type Chip<'a> = (&'a str, &'a str, &'a [&'a str]);

pub fn filter_query(mode: &str, chips: &[Chip]) -> String {
    let filters = chips
        .iter()
        .map(|(field, op, values)| json!({ "field": field, "op": op, "values": values }))
        .collect::<Vec<_>>();
    json!({ "match": mode, "filters": filters }).to_string()
}

/// Opens a database with two connected libraries, `SOURCE` and `DESTINATION`.
pub async fn seeded_database() -> TestDatabase {
    let database = TestDatabase::create().await;
    seed(&database.pool).await;
    database
}

pub async fn seed(pool: &PgPool) {
    providers::seed(pool, Uuid::from_u128(0xff), "fixture", b"").await;
    for library in [SOURCE, DESTINATION] {
        seed_library(pool, library).await;
    }
}

pub async fn seed_library(pool: &PgPool, library: Uuid) {
    let connection = connection_id(library);
    let account = account_id(library);
    connections::seed(pool, ADMIN_ID, connection, PROVIDER, "ready").await;
    sqlx::query(
        r#"
INSERT INTO accounts (
    id, connection_id, provider_key_namespace, provider_key_value,
    display_name, first_seen_at, last_seen_at
) VALUES (
    $1, $2, 'fixture', $3, 'Account', current_timestamp, current_timestamp
)
"#,
    )
    .bind(account)
    .bind(connection)
    .bind(account.to_string())
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        r#"
INSERT INTO libraries (
    id, connection_id, account_id, provider_key_namespace, provider_key_value,
    display_name, kind_namespace, kind_name, availability, included,
    first_seen_at, last_seen_at
) VALUES (
    $1, $2, $3, 'fixture', $4,
    'Source', 'fixture', 'library', 'available', TRUE,
    current_timestamp, current_timestamp
)
"#,
    )
    .bind(library)
    .bind(connection)
    .bind(account)
    .bind(library.to_string())
    .execute(pool)
    .await
    .unwrap();
}

pub const fn account_id(library: Uuid) -> Uuid {
    Uuid::from_u128(library.as_u128() - 1)
}

pub const fn connection_id(library: Uuid) -> Uuid {
    Uuid::from_u128(library.as_u128() - 2)
}
