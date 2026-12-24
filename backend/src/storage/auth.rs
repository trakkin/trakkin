mod accounts;

pub(crate) use accounts::{Account, AccountChange};

use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use tokio::sync::watch;
use uuid::Uuid;

use super::{
    audit,
    connections::{ConnectionMasterKey, decrypt_secret, encrypt_secret},
};
use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::auth::{OWNER_ID, OidcSettings, User},
    services::instance::Preferences,
};

const OIDC_KEY: &str = "trakkin:oidc";

pub(crate) enum SessionSource {
    Password(String),
    Oidc(Option<Uuid>),
    Setup,
}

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

#[derive(sqlx::FromRow)]
pub(crate) struct ActiveSession {
    #[sqlx(flatten)]
    pub user: User,
    pub issued_at: OffsetDateTime,
    pub expires_at: Option<OffsetDateTime>,
}

pub(crate) struct AuthStore {
    pool: PgPool,
    master_key: ConnectionMasterKey,
    preferences: watch::Receiver<Preferences>,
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

#[cfg(feature = "embedded-database")]
pub(crate) async fn rotate_oidc(
    tx: &mut PgConnection,
    old: &ConnectionMasterKey,
    new: &ConnectionMasterKey,
) -> Result<(), super::connections::ConnectionPersistenceError> {
    if let Some((id, nonce, ciphertext)) = sqlx::query_as::<_, (Uuid, Vec<u8>, Vec<u8>)>(
        "SELECT id, nonce, ciphertext FROM login_oidc FOR UPDATE",
    )
    .fetch_optional(&mut *tx)
    .await?
    {
        let plaintext = decrypt_secret(old, id, OIDC_KEY, &nonce, &ciphertext)?;
        let (nonce, ciphertext) = encrypt_secret(new, id, OIDC_KEY, &plaintext)?;
        sqlx::query("UPDATE login_oidc SET nonce = $1, ciphertext = $2")
            .bind(nonce)
            .bind(ciphertext)
            .execute(tx)
            .await?;
    }
    Ok(())
}

pub(crate) async fn remove_unreadable_oidc(
    tx: &mut PgConnection,
    master_key: &ConnectionMasterKey,
) -> Result<bool, super::connections::ConnectionPersistenceError> {
    let unreadable = sqlx::query_as::<_, (Uuid, Vec<u8>, Vec<u8>)>(
        "SELECT id, nonce, ciphertext FROM login_oidc",
    )
    .fetch_optional(&mut *tx)
    .await?
    .is_some_and(|(id, nonce, ciphertext)| {
        decrypt_secret(master_key, id, OIDC_KEY, &nonce, &ciphertext).is_err()
    });
    if unreadable {
        sqlx::query("DELETE FROM login_oidc").execute(tx).await?;
    }
    Ok(unreadable)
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

async fn has_login(
    conn: &mut PgConnection,
    id: Uuid,
    provider: &str,
) -> Result<bool, ApplicationError> {
    sqlx::query_scalar(
        "SELECT EXISTS(
    SELECT 1 FROM login_identities WHERE user_id = $1 AND provider = $2
)",
    )
    .bind(id)
    .bind(provider)
    .fetch_one(conn)
    .await
    .map_err(unavailable)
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
    pub fn new(
        pool: PgPool,
        master_key: ConnectionMasterKey,
        preferences: watch::Receiver<Preferences>,
    ) -> Self {
        Self {
            pool,
            master_key,
            preferences,
        }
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
        let mut settings: OidcSettings =
            serde_json::from_slice(&data).map_err(|_| settings_error())?;
        settings.id = Some(id);
        Ok(Some(settings))
    }

    async fn save_oidc(
        &self,
        tx: &mut PgConnection,
        settings: &OidcSettings,
    ) -> Result<(), ApplicationError> {
        let id = settings.id.ok_or_else(settings_error)?;
        let data = serde_json::to_vec(settings).map_err(|_| settings_error())?;
        let (nonce, ciphertext) =
            encrypt_secret(&self.master_key, id, OIDC_KEY, &data).map_err(|_| settings_error())?;
        let result = sqlx::query(
            "INSERT INTO login_oidc (id, nonce, ciphertext) VALUES ($1, $2, $3)
ON CONFLICT DO NOTHING",
        )
        .bind(id)
        .bind(nonce)
        .bind(ciphertext)
        .execute(tx)
        .await
        .map_err(unavailable)?;
        if result.rows_affected() == 0 {
            return Err(invalid("OpenID Connect is already configured"));
        }
        Ok(())
    }

    pub async fn has_login(&self, id: Uuid, provider: &str) -> Result<bool, ApplicationError> {
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        has_login(&mut conn, id, provider).await
    }

    pub async fn add_password(&self, id: Uuid, login: Login<'_>) -> Result<(), ApplicationError> {
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        self.link_identity(&mut tx, id, login, None).await?;
        audit::owner(&mut tx, "Added administrator password", None).await?;
        tx.commit().await.map_err(unavailable)
    }

    pub async fn password_hash(&self, id: Uuid) -> Result<Option<String>, ApplicationError> {
        sqlx::query_scalar(
            "SELECT password_hash FROM login_identities
WHERE user_id = $1 AND provider = 'password'",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(unavailable)
    }

    pub async fn replace_password(
        &self,
        id: Uuid,
        token: &str,
        previous: &str,
        replacement: &str,
    ) -> Result<(), ApplicationError> {
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        let changed = sqlx::query(
            "UPDATE login_identities SET password_hash = $1
WHERE user_id = $2 AND provider = 'password' AND password_hash = $3",
        )
        .bind(replacement)
        .bind(id)
        .bind(previous)
        .execute(&mut *tx)
        .await
        .map_err(unavailable)?;
        if changed.rows_affected() != 1 {
            return Err(invalid("Password changed during the request. Try again."));
        }
        sqlx::query("DELETE FROM login_sessions WHERE user_id = $1 AND token_hash <> $2")
            .bind(id)
            .bind(Sha256::digest(token).as_slice())
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        audit::owner(&mut tx, "Changed administrator password", None).await?;
        tx.commit().await.map_err(unavailable)
    }

    pub async fn connect_oidc(
        &self,
        id: Uuid,
        subject: &str,
        settings: &OidcSettings,
        previous: Option<(Uuid, String)>,
        session: &[u8; 32],
    ) -> Result<(), ApplicationError> {
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        let mut keep_session = false;
        let action = if let Some((old, issuer)) = previous {
            keep_session = sqlx::query(
                "UPDATE login_sessions SET oidc_id = NULL
WHERE token_hash = $1 AND oidc_id = $2 AND user_id = $3",
            )
            .bind(session.as_slice())
            .bind(old)
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?
            .rows_affected()
                == 1;
            let deleted = sqlx::query("DELETE FROM login_oidc WHERE id = $1")
                .bind(old)
                .execute(&mut *tx)
                .await
                .map_err(unavailable)?;
            if deleted.rows_affected() != 1 {
                return Err(invalid("The identity provider changed. Try again."));
            }
            sqlx::query("DELETE FROM login_identities WHERE user_id = $1 AND provider = $2")
                .bind(id)
                .bind(issuer)
                .execute(&mut *tx)
                .await
                .map_err(unavailable)?;
            "Updated OpenID Connect"
        } else {
            "Connected OpenID Connect"
        };
        self.link_identity(
            &mut tx,
            id,
            Login::External {
                provider: &settings.issuer,
                subject,
            },
            Some(settings),
        )
        .await?;
        if keep_session {
            sqlx::query("UPDATE login_sessions SET oidc_id = $1 WHERE token_hash = $2")
                .bind(settings.id)
                .bind(session.as_slice())
                .execute(&mut *tx)
                .await
                .map_err(unavailable)?;
        }
        audit::owner(&mut tx, action, None).await?;
        tx.commit().await.map_err(unavailable)
    }

    async fn link_identity(
        &self,
        tx: &mut PgConnection,
        id: Uuid,
        login: Login<'_>,
        settings: Option<&OidcSettings>,
    ) -> Result<(), ApplicationError> {
        if !login.insert(tx, id).await? {
            return Err(invalid("This sign-in identity is already in use"));
        }
        if let Some(settings) = settings {
            self.save_oidc(tx, settings).await?;
        }
        Ok(())
    }

    pub async fn disconnect_oidc(
        &self,
        admin: Uuid,
        provider: &OidcSettings,
    ) -> Result<(), ApplicationError> {
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        sqlx::query("SELECT singleton FROM instance_settings FOR UPDATE")
            .fetch_one(&mut *tx)
            .await
            .map_err(unavailable)?;
        if !self.preferences.borrow().password_enabled
            || !has_login(&mut tx, admin, "password").await?
        {
            return Err(invalid(
                "Enable an administrator password before disconnecting OpenID Connect",
            ));
        }
        let result = sqlx::query("DELETE FROM login_oidc WHERE id = $1")
            .bind(provider.id)
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        if result.rows_affected() > 0 {
            audit::owner(&mut tx, "Disconnected OpenID Connect", None).await?;
            sqlx::query("DELETE FROM login_identities WHERE user_id = $1 AND provider = $2")
                .bind(admin)
                .bind(&provider.issuer)
                .execute(&mut *tx)
                .await
                .map_err(unavailable)?;
        }
        tx.commit().await.map_err(unavailable)
    }

    pub async fn sign_in_options(&self) -> Result<SignInOptions, ApplicationError> {
        let enabled = self.preferences.borrow().password_enabled;
        sqlx::query_as(
            "
SELECT
    NOT EXISTS (SELECT 1 FROM login_setup) AS setup_required,
    $1 AND EXISTS (
        SELECT 1 FROM login_identities WHERE provider = 'password'
    ) AS password,
    EXISTS(SELECT 1 FROM login_oidc) AS oidc",
        )
        .bind(enabled)
        .fetch_one(&self.pool)
        .await
        .map_err(unavailable)
    }

    pub async fn password(
        &self,
        username: &str,
    ) -> Result<Option<(Uuid, String)>, ApplicationError> {
        let enabled = self.preferences.borrow().password_enabled;
        sqlx::query_as(
            "SELECT i.user_id, i.password_hash FROM login_identities AS i
INNER JOIN app_users AS u ON i.user_id = u.id
WHERE
    i.provider = 'password' AND i.subject = $1 AND NOT u.disabled
    AND $2",
        )
        .bind(username)
        .bind(enabled)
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
        self.link_identity(&mut tx, OWNER_ID, login, settings)
            .await?;
        tx.commit().await.map_err(unavailable)
    }

    pub async fn create_user(
        &self,
        name: &str,
        login: Login<'_>,
    ) -> Result<Option<Uuid>, ApplicationError> {
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        let external = matches!(login, Login::External { .. });
        if external && !self.preferences.borrow().allow_registration {
            return Err(ApplicationError::new(
                ApplicationErrorCode::AccessDenied,
                "Registration is closed",
            ));
        }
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
        source: SessionSource,
    ) -> Result<Option<i64>, ApplicationError> {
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
        let (hash, oidc_id) = match source {
            SessionSource::Password(hash) => (Some(hash), None),
            SessionSource::Oidc(id) => (None, id),
            SessionSource::Setup => (None, None),
        };
        let (password_enabled, lifetime, idle) = {
            let policy = self.preferences.borrow();
            (policy.password_enabled, policy.lifetime, policy.idle)
        };
        if let Some(hash) = hash {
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
            if !password_enabled || !valid {
                return Err(denied());
            }
        }
        sqlx::query(
            "DELETE FROM login_sessions
WHERE
    expires_at <= current_timestamp OR token_hash = $1
    OR last_active_at + idle_seconds * INTERVAL '1 second' <= current_timestamp",
        )
        .bind(previous.map(|token| Sha256::digest(token).to_vec()))
        .execute(&mut *tx)
        .await
        .map_err(unavailable)?;
        sqlx::query(
            "INSERT INTO login_sessions (
    token_hash, user_id, expires_at, oidc_id, idle_seconds
)
VALUES ($1, $2, current_timestamp + $3::BIGINT * INTERVAL '1 second', $4, $5)",
        )
        .bind(Sha256::digest(token).as_slice())
        .bind(user)
        .bind(lifetime)
        .bind(oidc_id)
        .bind(idle)
        .execute(&mut *tx)
        .await
        .map_err(unavailable)?;
        tx.commit().await.map_err(unavailable)?;
        Ok(lifetime)
    }

    pub async fn session(
        &self,
        token: &str,
        active: bool,
    ) -> Result<Option<ActiveSession>, ApplicationError> {
        sqlx::query_as(
            "WITH valid AS (
    SELECT user_id, token_hash, issued_at, expires_at, idle_seconds
    FROM login_sessions
    WHERE
        token_hash = $1
        AND (expires_at IS NULL OR expires_at > current_timestamp)
        AND (
            idle_seconds IS NULL
            OR last_active_at + idle_seconds * INTERVAL '1 second'
            > current_timestamp
        )
),

touched AS (
    UPDATE login_sessions AS s SET last_active_at = current_timestamp
    FROM valid AS v
    WHERE $2 AND v.idle_seconds IS NOT NULL AND s.token_hash = v.token_hash
)

SELECT u.id, u.name, u.admin, v.issued_at, v.expires_at
FROM valid AS v JOIN app_users AS u ON u.id = v.user_id WHERE NOT u.disabled",
        )
        .bind(Sha256::digest(token).as_slice())
        .bind(active)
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
