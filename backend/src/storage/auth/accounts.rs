use uuid::Uuid;

use super::AuthStore;
use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::auth::{Account, AccountChange},
    storage::{audit, connections::clear_connection_secrets},
};

impl AuthStore {
    pub(crate) async fn accounts(&self) -> Result<Vec<Account>, ApplicationError> {
        sqlx::query_as(
            r#"
SELECT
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
    u.last_sign_in_at
FROM app_users AS u
ORDER BY u.admin DESC, LOWER(u.name), u.id
"#,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(ApplicationError::from)
    }

    pub(crate) async fn change_account(
        &self,
        id: Uuid,
        change: AccountChange,
    ) -> Result<Vec<Uuid>, ApplicationError> {
        let mut tx = self.pool.begin().await?;
        let (name, admin): (String, bool) =
            sqlx::query_as("SELECT name, admin FROM app_users WHERE id = $1 FOR UPDATE")
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or_else(|| {
                    ApplicationError::new(
                        ApplicationErrorCode::UserNotFound,
                        "This user no longer exists.",
                    )
                })?;
        if admin {
            return Err(ApplicationError::invalid(
                "Choose a non-administrator account.",
            ));
        }
        let mut connections = Vec::new();
        let action = match change {
            AccountChange::ResetPassword(hash) => {
                let result = sqlx::query(
                    r#"
UPDATE login_identities SET password_hash = $2
WHERE user_id = $1 AND provider = 'password'
"#,
                )
                .bind(id)
                .bind(hash)
                .execute(&mut *tx)
                .await?;
                if result.rows_affected() == 0 {
                    return Err(ApplicationError::invalid(
                        "This account has no local password.",
                    ));
                }
                "Reset password"
            }
            AccountChange::Disable(disabled) => {
                sqlx::query("UPDATE app_users SET disabled = $2 WHERE id = $1")
                    .bind(id)
                    .bind(disabled)
                    .execute(&mut *tx)
                    .await?;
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
                .await?;
                for connection in &connections {
                    clear_connection_secrets(&mut tx, *connection).await?;
                }
                sqlx::query("DELETE FROM app_users WHERE id = $1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                "Deleted account"
            }
        };
        sqlx::query("DELETE FROM login_sessions WHERE user_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        audit::owner(&mut tx, action, Some(&name)).await?;
        tx.commit().await?;
        Ok(connections)
    }
}
