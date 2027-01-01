use trakkin_provider_sdk::control::AuthenticationState;
use uuid::Uuid;

use super::{ConnectionError, ConnectionStore, cancel_reconnect, lock_active, require_artifact};
use crate::models::connections::{AuthenticationSession, SaveAuthentication};

impl ConnectionStore {
    pub async fn authentication(
        &self,
        authentication_id: Uuid,
    ) -> Result<Option<AuthenticationSession>, ConnectionError> {
        Ok(sqlx::query_as(
            r#"
SELECT
    id, connection_id, provider_authentication_id, method, expires_at,
    status IN ('waiting', 'input_required') AS active
FROM authentication_sessions
WHERE id = $1
"#,
        )
        .bind(authentication_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn save_authentication(
        &self,
        command: SaveAuthentication,
    ) -> Result<(), ConnectionError> {
        let mut tx = self.pool.begin().await?;
        require_artifact(&mut tx, command.connection_id, command.expected_artifact).await?;
        lock_active(&mut tx, command.connection_id).await?;
        if matches!(
            command.progress.state,
            AuthenticationState::Completed { .. }
        ) {
            sqlx::query(
                r#"
UPDATE connections SET execution_revision = execution_revision + 1
WHERE id = $1
"#,
            )
            .bind(command.connection_id)
            .execute(&mut *tx)
            .await?;
        }
        cancel_reconnect(&mut tx, command.connection_id).await?;
        let saved = sqlx::query(
            r#"
INSERT INTO authentication_sessions (
    id, connection_id, provider_authentication_id, method, status,
    expires_at, created_at, updated_at
) VALUES ($1, $2, $3, $4, $5, $6, current_timestamp, current_timestamp)
ON CONFLICT (id) DO UPDATE SET
    provider_authentication_id = excluded.provider_authentication_id,
    method = excluded.method,
    status = excluded.status,
    expires_at = excluded.expires_at,
    updated_at = excluded.updated_at
WHERE authentication_sessions.connection_id = excluded.connection_id
"#,
        )
        .bind(command.authentication_id)
        .bind(command.connection_id)
        .bind(&command.progress.authentication_id)
        .bind(command.method)
        .bind(command.progress.state.name())
        .bind(command.expires_at)
        .execute(&mut *tx)
        .await?;
        if saved.rows_affected() == 0 {
            return Err(ConnectionError::AuthenticationMismatch);
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn cancel_authentication(
        &self,
        authentication_id: Uuid,
        connection_id: Uuid,
        expected_artifact: Uuid,
    ) -> Result<(), ConnectionError> {
        let mut tx = self.pool.begin().await?;
        require_artifact(&mut tx, connection_id, Some(expected_artifact)).await?;
        lock_active(&mut tx, connection_id).await?;
        let cancelled = sqlx::query(
            r#"
UPDATE authentication_sessions
SET status = 'cancelled', updated_at = current_timestamp
WHERE
    id = $1 AND connection_id = $2
    AND status IN ('waiting', 'input_required')
"#,
        )
        .bind(authentication_id)
        .bind(connection_id)
        .execute(&mut *tx)
        .await?;
        if cancelled.rows_affected() == 0 {
            return Err(ConnectionError::AuthenticationNotActive);
        }
        tx.commit().await?;
        Ok(())
    }
}
