use sqlx::PgPool;
use uuid::Uuid;

pub async fn seed(pool: &PgPool, user: Uuid, connection: Uuid, provider: &str, status: &str) {
    sqlx::query(
        r#"
INSERT INTO connections (
    id, user_id, provider_id, display_name, status, created_at, updated_at
) VALUES ($1, $2, $3, 'Fixture', $4, current_timestamp, current_timestamp)
"#,
    )
    .bind(connection)
    .bind(user)
    .bind(provider)
    .bind(status)
    .execute(pool)
    .await
    .unwrap();
}
