pub mod activity;
pub(crate) mod audit;
pub mod auth;
pub mod catalog;
pub mod connections;
pub mod database;
pub mod discovery;
pub mod images;
pub mod mappings;
pub mod notifications;
pub mod operations;
pub mod sync;

/// Escapes text for `LIKE`, so that it only matches itself.
fn escape_like(text: &str) -> String {
    text.replace('\\', r"\\")
        .replace('%', r"\%")
        .replace('_', r"\_")
}

/// A `LIKE` pattern for values that contain the text.
fn contains_pattern(text: &str) -> String {
    format!("%{}%", escape_like(text))
}

async fn begin_read(
    pool: &sqlx::PgPool,
) -> Result<sqlx::Transaction<'_, sqlx::Postgres>, sqlx::Error> {
    pool.begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .await
}
