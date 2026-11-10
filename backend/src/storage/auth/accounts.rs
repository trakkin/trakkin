use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{AuthStore, invalid, unavailable};
use crate::{
    error::{ApplicationError, IntoApplicationError},
    storage::{audit, connections::clear_connection_secrets},
};

#[derive(Serialize, sqlx::FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "A workspace account, its sign-in methods, and its last sign-in in Unix milliseconds."
)]
pub(crate) struct Account {
    id: Uuid,
    name: String,
    admin: bool,
    disabled: bool,
    password: bool,
    oidc: bool,
    active_sessions: i64,
    last_sign_in_at: Option<i64>,
}

pub(crate) enum AccountChange {
    ResetPassword(String),
    Disable(bool),
    RevokeSessions,
    Delete,
}

impl AuthStore {
    pub(crate) async fn accounts(&self) -> Result<Vec<Account>, ApplicationError> {
        sqlx::query_as(
            "SELECT
    u.id,
    u.name,
    u.admin,
    u.disabled,
    EXISTS(
        SELECT 1 FROM login_identities
        WHERE user_id = u.id AND provider = 'password'
    ) AS password,
    EXISTS(
        SELECT 1 FROM login_identities
        WHERE user_id = u.id AND provider <> 'password'
    ) AS oidc,
    (
        SELECT COUNT(*) FROM login_sessions
        WHERE
            user_id = u.id
            AND (expires_at IS NULL OR expires_at > CURRENT_TIMESTAMP)
            AND (
                idle_seconds IS NULL
                OR last_active_at + idle_seconds * INTERVAL '1 second'
                > CURRENT_TIMESTAMP
            )
    ) AS active_sessions,
    (EXTRACT(EPOCH FROM u.last_sign_in_at) * 1000)::BIGINT AS last_sign_in_at
FROM app_users AS u
ORDER BY u.admin DESC, LOWER(u.name), u.id",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(unavailable)
    }

    pub(crate) async fn change_account(
        &self,
        id: Uuid,
        change: AccountChange,
    ) -> Result<Vec<Uuid>, ApplicationError> {
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        let name: String =
            sqlx::query_scalar("SELECT name FROM app_users WHERE id = $1 AND NOT admin FOR UPDATE")
                .bind(id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(unavailable)?
                .ok_or_else(|| invalid("Choose an existing non-administrator account"))?;
        let mut connections = Vec::new();
        let action = match change {
            AccountChange::ResetPassword(hash) => {
                let result = sqlx::query(
                    "UPDATE login_identities SET password_hash = $2
WHERE user_id = $1 AND provider = 'password'",
                )
                .bind(id)
                .bind(hash)
                .execute(&mut *tx)
                .await
                .map_err(unavailable)?;
                if result.rows_affected() == 0 {
                    return Err(invalid("This account has no local password"));
                }
                "Reset password"
            }
            AccountChange::Disable(disabled) => {
                sqlx::query("UPDATE app_users SET disabled = $2 WHERE id = $1")
                    .bind(id)
                    .bind(disabled)
                    .execute(&mut *tx)
                    .await
                    .map_err(unavailable)?;
                if disabled {
                    "Disabled account"
                } else {
                    "Enabled account"
                }
            }
            AccountChange::RevokeSessions => "Revoked sessions",
            AccountChange::Delete => {
                connections = sqlx::query_scalar(
                    "SELECT id FROM connections WHERE user_id = $1 ORDER BY id FOR UPDATE",
                )
                .bind(id)
                .fetch_all(&mut *tx)
                .await
                .map_err(unavailable)?;
                for connection in &connections {
                    clear_connection_secrets(&mut tx, *connection)
                        .await
                        .map_err(IntoApplicationError::into_application_error)?;
                }
                sqlx::query("DELETE FROM app_users WHERE id = $1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await
                    .map_err(unavailable)?;
                "Deleted account"
            }
        };
        sqlx::query("DELETE FROM login_sessions WHERE user_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        audit::owner(&mut tx, action, Some(&name)).await?;
        tx.commit().await.map_err(unavailable)?;
        Ok(connections)
    }
}
