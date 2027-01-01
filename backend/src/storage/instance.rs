use sqlx::{Executor, PgConnection, PgPool, Postgres, types::Json};
use time::OffsetDateTime;

use crate::models::instance::Values;

#[derive(sqlx::FromRow, Default)]
pub(crate) struct Network {
    pub(crate) public_url: Option<String>,
    pub(crate) bind_address: Option<String>,
}

#[derive(sqlx::FromRow, Default)]
pub(crate) struct Maintenance {
    #[sqlx(flatten)]
    pub network: Network,
    pub database_bytes: Option<i64>,
    pub attention: Vec<String>,
    pub release_version: Option<String>,
    pub release_checked_at: Option<OffsetDateTime>,
    pub release_check_failed: bool,
}

pub(crate) async fn network(pool: &PgPool) -> Result<Network, sqlx::Error> {
    sqlx::query_as("SELECT public_url, bind_address FROM instance_settings WHERE singleton")
        .fetch_one(pool)
        .await
}

pub(crate) async fn lock_network(tx: &mut PgConnection) -> Result<Network, sqlx::Error> {
    sqlx::query_as(
        r#"
SELECT public_url, bind_address FROM instance_settings
WHERE singleton FOR UPDATE
"#,
    )
    .fetch_one(tx)
    .await
}

pub(crate) async fn save_network(
    tx: &mut PgConnection,
    network: &Network,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
UPDATE instance_settings SET public_url = $1, bind_address = $2
WHERE singleton
"#,
    )
    .bind(&network.public_url)
    .bind(&network.bind_address)
    .execute(tx)
    .await?;
    Ok(())
}

pub(crate) async fn options<'a>(
    tx: impl Executor<'a, Database = Postgres>,
) -> Result<Values, sqlx::Error> {
    let Json(values) = sqlx::query_scalar("SELECT options FROM instance_settings WHERE singleton")
        .fetch_one(tx)
        .await?;
    Ok(values)
}

pub(crate) async fn save_options(
    tx: &mut PgConnection,
    values: &Values,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE instance_settings SET options = $1 WHERE singleton")
        .bind(Json(values))
        .execute(tx)
        .await?;
    Ok(())
}

pub(crate) async fn maintenance(pool: &PgPool) -> Result<Maintenance, sqlx::Error> {
    sqlx::query_as(
        r#"
SELECT
    public_url,
    bind_address,
    pg_database_size(current_database()) AS database_bytes,
    array(
        SELECT title FROM notifications
        WHERE
            user_id IS NULL AND resolved_at IS NULL AND dismissed_at IS NULL
            AND severity IN ('warning', 'error')
        ORDER BY updated_at DESC LIMIT 8
    ) AS attention,
    release_version,
    release_checked_at,
    release_check_failed
FROM instance_settings WHERE singleton
"#,
    )
    .fetch_one(pool)
    .await
}

pub(crate) async fn release_version(pool: &PgPool) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT release_version FROM instance_settings WHERE singleton")
        .fetch_one(pool)
        .await
}

pub(crate) async fn last_check(pool: &PgPool) -> Result<Option<OffsetDateTime>, sqlx::Error> {
    sqlx::query_scalar("SELECT release_checked_at FROM instance_settings WHERE singleton")
        .fetch_one(pool)
        .await
}

pub(crate) async fn save_check(pool: &PgPool, version: Option<&str>) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
UPDATE instance_settings SET
    release_checked_at = current_timestamp,
    release_version = coalesce($1, release_version),
    release_check_failed = $1 IS NULL
WHERE singleton
"#,
    )
    .bind(version)
    .execute(pool)
    .await?;
    Ok(())
}
