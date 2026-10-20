use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::auth::{OWNER_ID, User},
};

pub(crate) struct AuthStore {
    pool: PgPool,
}

fn invalid(message: &str) -> ApplicationError {
    ApplicationError::new(ApplicationErrorCode::InvalidRequest, message)
}

fn unavailable(error: sqlx::Error) -> ApplicationError {
    tracing::error!(sqlstate = ?error.as_database_error().and_then(|e| e.code()), "account storage operation failed");
    ApplicationError::internal("Account storage is unavailable")
}

async fn complete_setup(conn: &mut PgConnection, enabled: bool) -> Result<(), ApplicationError> {
    let result = sqlx::query(
        "INSERT INTO login_setup (authentication_enabled) VALUES ($1)
ON CONFLICT DO NOTHING",
    )
    .bind(enabled)
    .execute(conn)
    .await
    .map_err(unavailable)?;
    if result.rows_affected() == 0 {
        return Err(invalid(
            "Setup is already complete. Reload Trakkin to continue.",
        ));
    }
    Ok(())
}

impl AuthStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn authentication_enabled(&self) -> Result<Option<bool>, ApplicationError> {
        sqlx::query_scalar("SELECT authentication_enabled FROM login_setup")
            .fetch_optional(&self.pool)
            .await
            .map_err(unavailable)
    }

    pub async fn disable_authentication(&self) -> Result<(), ApplicationError> {
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        complete_setup(&mut conn, false).await
    }

    pub async fn require_authentication(&self) -> Result<(), ApplicationError> {
        sqlx::query("DELETE FROM login_setup WHERE NOT authentication_enabled")
            .execute(&self.pool)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    pub async fn revoke_sessions(&self) -> Result<(), ApplicationError> {
        sqlx::query("DELETE FROM login_sessions")
            .execute(&self.pool)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    pub async fn password(&self, name: &str) -> Result<Option<(Uuid, String)>, ApplicationError> {
        sqlx::query_as("SELECT id, password_hash FROM app_users WHERE lower(name) = lower($1)")
            .bind(name)
            .fetch_optional(&self.pool)
            .await
            .map_err(unavailable)
    }

    pub async fn setup_owner(&self, name: &str, hash: &str) -> Result<(), ApplicationError> {
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        complete_setup(&mut tx, true).await?;
        sqlx::query("INSERT INTO app_users (id, name, password_hash) VALUES ($1, $2, $3)")
            .bind(OWNER_ID)
            .bind(name)
            .bind(hash)
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        tx.commit().await.map_err(unavailable)
    }

    pub async fn start_session(
        &self,
        user: Uuid,
        token: &str,
        previous: Option<&str>,
        seconds: i64,
    ) -> Result<(), ApplicationError> {
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        sqlx::query(
            "DELETE FROM login_sessions
WHERE expires_at <= current_timestamp OR token_hash = $1",
        )
        .bind(previous.map(|token| Sha256::digest(token).to_vec()))
        .execute(&mut *tx)
        .await
        .map_err(unavailable)?;
        sqlx::query(
            "INSERT INTO login_sessions (token_hash, user_id, expires_at)
VALUES ($1, $2, current_timestamp + $3::BIGINT * INTERVAL '1 second')",
        )
        .bind(Sha256::digest(token).as_slice())
        .bind(user)
        .bind(seconds)
        .execute(&mut *tx)
        .await
        .map_err(unavailable)?;
        tx.commit().await.map_err(unavailable)
    }

    pub async fn session(&self, token: &str) -> Result<Option<User>, ApplicationError> {
        sqlx::query_as(
            "SELECT u.id, u.name
FROM login_sessions AS s
INNER JOIN app_users AS u ON s.user_id = u.id
WHERE s.token_hash = $1 AND s.expires_at > current_timestamp",
        )
        .bind(Sha256::digest(token).as_slice())
        .fetch_optional(&self.pool)
        .await
        .map_err(unavailable)
    }

    pub async fn end_session(&self, token: &str) -> Result<(), ApplicationError> {
        sqlx::query("DELETE FROM login_sessions WHERE token_hash = $1")
            .bind(Sha256::digest(token).as_slice())
            .execute(&self.pool)
            .await
            .map_err(unavailable)?;
        Ok(())
    }
}
