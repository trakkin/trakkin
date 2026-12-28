use sqlx::FromRow;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{ConnectionPersistenceError, PostgresConnectionRepository, lock_active_connection};
use crate::services::connections::{
    MarkAuthenticationCancelled, SaveAuthenticationStep, StoredAuthenticationSession,
};

#[derive(FromRow)]
struct AuthenticationSessionRow {
    id: Uuid,
    connection_id: Uuid,
    provider_authentication_id: String,
    method: String,
    active: bool,
    expires_at: OffsetDateTime,
}

impl PostgresConnectionRepository {
    pub async fn save_authentication_step(
        &self,
        command: SaveAuthenticationStep,
    ) -> Result<(), ConnectionPersistenceError> {
        if command.method.is_empty()
            || command.step.authentication_id.is_empty()
            || command.expires_at <= command.updated_at
        {
            return Err(ConnectionPersistenceError::InvalidAuthenticationSession);
        }
        let status = command.step.state.name();
        let mut transaction = self.pool.begin().await?;
        super::require_artifact(
            &mut transaction,
            command.connection_id,
            command.expected_artifact,
        )
        .await?;
        lock_active_connection(&mut transaction, command.connection_id).await?;
        if status == "completed" {
            sqlx::query(
                "UPDATE connections SET execution_revision = execution_revision + 1 WHERE id = $1",
            )
            .bind(command.connection_id)
            .execute(&mut *transaction)
            .await?;
        }
        super::cancel_reconnect(&mut transaction, command.connection_id).await?;
        let result = sqlx::query(
            "INSERT INTO authentication_sessions (
    id, connection_id, provider_authentication_id, method, status,
    expires_at, created_at, updated_at
) VALUES ($1, $2, $3, $4, $5, $6, $7, $7)
ON CONFLICT (id) DO UPDATE SET
    provider_authentication_id = excluded.provider_authentication_id,
    method = excluded.method,
    status = excluded.status,
    expires_at = excluded.expires_at,
    updated_at = excluded.updated_at
WHERE authentication_sessions.connection_id = excluded.connection_id
",
        )
        .bind(command.authentication_id)
        .bind(command.connection_id)
        .bind(&command.step.authentication_id)
        .bind(command.method)
        .bind(status)
        .bind(command.expires_at)
        .bind(command.updated_at)
        .execute(&mut *transaction)
        .await?;
        if result.rows_affected() != 1 {
            return Err(ConnectionPersistenceError::AuthenticationConnectionMismatch);
        }
        transaction.commit().await?;
        Ok(())
    }

    pub async fn load_authentication_session(
        &self,
        authentication_id: Uuid,
    ) -> Result<Option<StoredAuthenticationSession>, ConnectionPersistenceError> {
        let session = sqlx::query_as::<_, AuthenticationSessionRow>(
            "SELECT
    id, connection_id, provider_authentication_id, method, expires_at,
    status IN ('waiting', 'input_required') AS active
FROM authentication_sessions
WHERE id = $1
",
        )
        .bind(authentication_id)
        .fetch_optional(&self.pool)
        .await?
        .map(|row| StoredAuthenticationSession {
            authentication_id: row.id,
            connection_id: row.connection_id,
            provider_authentication_id: row.provider_authentication_id,
            method: row.method,
            active: row.active,
            expires_at: row.expires_at,
        });
        Ok(session)
    }

    pub async fn mark_authentication_cancelled(
        &self,
        command: MarkAuthenticationCancelled,
    ) -> Result<(), ConnectionPersistenceError> {
        let mut transaction = self.pool.begin().await?;
        super::require_artifact(
            &mut transaction,
            command.connection_id,
            Some(command.expected_artifact),
        )
        .await?;
        lock_active_connection(&mut transaction, command.connection_id).await?;
        let result = sqlx::query(
            "UPDATE authentication_sessions
SET
    status = 'cancelled',
    updated_at = $1
WHERE id = $2 AND connection_id = $3 AND status IN ('waiting', 'input_required')
",
        )
        .bind(command.cancelled_at)
        .bind(command.authentication_id)
        .bind(command.connection_id)
        .execute(&mut *transaction)
        .await?;
        if result.rows_affected() != 1 {
            return Err(ConnectionPersistenceError::AuthenticationNotActive);
        }
        transaction.commit().await?;
        Ok(())
    }
}
