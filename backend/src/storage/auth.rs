mod accounts;

pub(crate) use accounts::{Account, AccountChange};

use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use super::{
    audit,
    connections::{ConnectionMasterKey, decrypt_secret, encrypt_secret},
};
use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::auth::{OWNER_ID, OidcSettings, User},
};

const OIDC_KEY: &str = "trakkin:oidc";

pub(crate) enum Login<'a> {
    Password { username: &'a str, hash: &'a str },
    External { provider: &'a str, subject: &'a str },
}

#[derive(sqlx::FromRow)]
pub(crate) struct SignInOptions {
    pub setup_required: bool,
    pub password: bool,
    pub oidc: bool,
}

pub(crate) struct AuthStore {
    pool: PgPool,
    master_key: ConnectionMasterKey,
}

impl Login<'_> {
    async fn insert(&self, tx: &mut PgConnection, id: Uuid) -> Result<bool, ApplicationError> {
        let (provider, subject, hash) = match *self {
            Self::Password { username, hash } => ("password", username, Some(hash)),
            Self::External { provider, subject } => (provider, subject, None),
        };
        let result = sqlx::query(
            "INSERT INTO login_identities (provider, subject, password_hash, user_id)
VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
        )
        .bind(provider)
        .bind(subject)
        .bind(hash)
        .bind(id)
        .execute(tx)
        .await
        .map_err(unavailable)?;
        Ok(result.rows_affected() == 1)
    }
}

fn invalid(message: &str) -> ApplicationError {
    ApplicationError::new(ApplicationErrorCode::InvalidRequest, message)
}

fn settings_error() -> ApplicationError {
    ApplicationError::internal("Sign-in settings are unavailable")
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
    pub fn new(pool: PgPool, master_key: ConnectionMasterKey) -> Self {
        Self { pool, master_key }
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

    pub async fn oidc(&self) -> Result<Option<OidcSettings>, ApplicationError> {
        let Some((id, nonce, ciphertext)) = sqlx::query_as::<_, (Uuid, Vec<u8>, Vec<u8>)>(
            "SELECT id, nonce, ciphertext FROM login_oidc",
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(unavailable)?
        else {
            return Ok(None);
        };
        let data = decrypt_secret(&self.master_key, id, OIDC_KEY, &nonce, &ciphertext)
            .map_err(|_| settings_error())?;
        serde_json::from_slice(&data)
            .map(Some)
            .map_err(|_| settings_error())
    }

    async fn save_oidc(
        &self,
        tx: &mut PgConnection,
        settings: &OidcSettings,
    ) -> Result<(), ApplicationError> {
        let id = crate::random_uuid()?;
        let data = serde_json::to_vec(settings).map_err(|_| settings_error())?;
        let (nonce, ciphertext) =
            encrypt_secret(&self.master_key, id, OIDC_KEY, &data).map_err(|_| settings_error())?;
        sqlx::query("INSERT INTO login_oidc (id, nonce, ciphertext) VALUES ($1, $2, $3)")
            .bind(id)
            .bind(nonce)
            .bind(ciphertext)
            .execute(tx)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    pub async fn sign_in_options(&self) -> Result<SignInOptions, ApplicationError> {
        sqlx::query_as(
            "
SELECT
    NOT EXISTS (SELECT 1 FROM login_setup) AS setup_required,
    EXISTS(
        SELECT 1 FROM login_identities WHERE provider = 'password'
    ) AS password,
    EXISTS(SELECT 1 FROM login_oidc) AS oidc",
        )
        .fetch_one(&self.pool)
        .await
        .map_err(unavailable)
    }

    pub async fn password(
        &self,
        username: &str,
    ) -> Result<Option<(Uuid, String)>, ApplicationError> {
        sqlx::query_as(
            "SELECT i.user_id, i.password_hash FROM login_identities AS i
INNER JOIN app_users AS u ON i.user_id = u.id
WHERE
    i.provider = 'password' AND i.subject = $1 AND NOT u.disabled",
        )
        .bind(username)
        .fetch_optional(&self.pool)
        .await
        .map_err(unavailable)
    }

    pub async fn identity(
        &self,
        provider: &str,
        subject: &str,
    ) -> Result<Option<Uuid>, ApplicationError> {
        sqlx::query_scalar(
            "SELECT user_id FROM login_identities WHERE provider = $1 AND subject = $2",
        )
        .bind(provider)
        .bind(subject)
        .fetch_optional(&self.pool)
        .await
        .map_err(unavailable)
    }

    pub async fn setup_owner(
        &self,
        name: &str,
        login: Login<'_>,
        settings: Option<&OidcSettings>,
    ) -> Result<(), ApplicationError> {
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        complete_setup(&mut tx, true).await?;
        sqlx::query("UPDATE app_users SET name = $2 WHERE id = $1")
            .bind(OWNER_ID)
            .bind(name)
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        if !login.insert(&mut tx, OWNER_ID).await? {
            return Err(invalid("This sign-in identity is already in use"));
        }
        if let Some(settings) = settings {
            self.save_oidc(&mut tx, settings).await?;
        }
        tx.commit().await.map_err(unavailable)
    }

    pub async fn create_user(
        &self,
        name: &str,
        login: Login<'_>,
    ) -> Result<Option<Uuid>, ApplicationError> {
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        let external = matches!(login, Login::External { .. });
        let id = sqlx::query_scalar("INSERT INTO app_users (name) VALUES ($1) RETURNING id")
            .bind(name)
            .fetch_one(&mut *tx)
            .await
            .map_err(unavailable)?;
        if !login.insert(&mut tx, id).await? {
            return Ok(None);
        }
        if external {
            audit::record(&mut tx, "OpenID Connect", "Provisioned account", Some(name)).await?;
        } else {
            audit::owner(&mut tx, "Created account", Some(name)).await?;
        }
        tx.commit().await.map_err(unavailable)?;
        Ok(Some(id))
    }

    pub async fn start_session(
        &self,
        user: Uuid,
        token: &str,
        previous: Option<&str>,
        password: Option<&str>,
        seconds: i64,
    ) -> Result<(), ApplicationError> {
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        let account = sqlx::query(
            "UPDATE app_users SET last_sign_in_at = current_timestamp
WHERE id = $1 AND NOT disabled",
        )
        .bind(user)
        .execute(&mut *tx)
        .await
        .map_err(unavailable)?;
        let denied = || {
            ApplicationError::new(
                ApplicationErrorCode::SignInRequired,
                "Sign-in is unavailable for this account",
            )
        };
        if account.rows_affected() == 0 {
            return Err(denied());
        }
        if let Some(hash) = password {
            let valid: bool = sqlx::query_scalar(
                "SELECT EXISTS(
    SELECT 1 FROM login_identities
    WHERE user_id = $1 AND provider = 'password' AND password_hash = $2
) AS valid",
            )
            .bind(user)
            .bind(hash)
            .fetch_one(&mut *tx)
            .await
            .map_err(unavailable)?;
            if !valid {
                return Err(denied());
            }
        }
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
            "SELECT u.id, u.name, u.admin
FROM login_sessions AS s
INNER JOIN app_users AS u ON s.user_id = u.id
WHERE
    s.token_hash = $1 AND s.expires_at > current_timestamp
    AND NOT u.disabled",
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
