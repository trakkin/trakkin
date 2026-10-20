mod password;

use serde::Serialize;
use sha2::{Digest, Sha256};
use trakkin_web::PublicUrl;
use uuid::Uuid;

use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::auth::User,
    storage::auth::AuthStore,
};

pub(crate) const SESSION_SECONDS: i64 = 24 * 60 * 60;

#[derive(Default)]
pub struct AuthConfig {
    pub policy: AuthPolicy,
    pub admin: Option<InitialAdmin>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum AuthPolicy {
    #[default]
    Guided,
    Required,
    Disabled,
}

pub struct InitialAdmin {
    pub username: String,
    pub password: String,
}

pub struct AuthService {
    store: AuthStore,
    policy: AuthPolicy,
    pub(crate) public_url: PublicUrl,
    setup_digest: Option<[u8; 32]>,
    attempts: password::Attempts,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub(crate) user: Option<User>,
    pub(crate) setup_required: bool,
    pub(crate) authentication_disabled: bool,
    pub(crate) can_disable_authentication: bool,
}

fn denied(message: &str) -> ApplicationError {
    ApplicationError::new(ApplicationErrorCode::AccessDenied, message)
}

fn invalid(message: &str) -> ApplicationError {
    ApplicationError::new(ApplicationErrorCode::InvalidRequest, message)
}

fn warn_disabled() {
    tracing::warn!("Authentication is disabled. Anyone who can reach Trakkin has access.");
}

fn setup_code() -> Result<[u8; 32], ApplicationError> {
    let mut bytes = [0; 12];
    getrandom::fill(&mut bytes)?;
    let code = hex::encode(bytes);
    let rule = "--------------------------------------------";
    eprintln!("\n{rule}\nTrakkin setup code: {code}\n{rule}\n");
    Ok(Sha256::digest(&code).into())
}

fn username(value: &str) -> Result<&str, ApplicationError> {
    let name = value.trim();
    if name.is_empty() || name.chars().count() > 120 || name.chars().any(char::is_control) {
        return Err(invalid("Use a username between 1 and 120 characters"));
    }
    Ok(name)
}

impl AuthService {
    pub(crate) async fn start(
        store: AuthStore,
        config: AuthConfig,
        public_url: PublicUrl,
    ) -> Result<Self, ApplicationError> {
        let enabled = match config.policy {
            AuthPolicy::Disabled => {
                store.revoke_sessions().await?;
                Some(false)
            }
            AuthPolicy::Required => {
                store.require_authentication().await?;
                store.authentication_enabled().await?
            }
            AuthPolicy::Guided => store.authentication_enabled().await?,
        };
        let mut auth = Self {
            store,
            policy: config.policy,
            public_url,
            setup_digest: None,
            attempts: password::Attempts::default(),
        };
        match enabled {
            Some(false) => warn_disabled(),
            Some(true) => auth.policy = AuthPolicy::Required,
            None => match config.admin {
                Some(admin) => auth.bootstrap(admin).await?,
                None => auth.setup_digest = Some(setup_code()?),
            },
        }
        Ok(auth)
    }

    async fn bootstrap(&self, admin: InitialAdmin) -> Result<(), ApplicationError> {
        match self.create_owner(&admin.username, admin.password).await {
            Ok(_) => Ok(()),
            Err(error)
                if error.code == ApplicationErrorCode::InvalidRequest
                    && self.store.authentication_enabled().await? == Some(true) =>
            {
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    pub(crate) async fn disabled(&self) -> Result<bool, ApplicationError> {
        match self.policy {
            AuthPolicy::Disabled => Ok(true),
            AuthPolicy::Required => Ok(false),
            AuthPolicy::Guided => Ok(self.store.authentication_enabled().await? == Some(false)),
        }
    }

    pub(crate) async fn verify_setup(&self, code: &str) -> Result<(), ApplicationError> {
        let digest = Sha256::digest(code.trim()).into();
        if self.setup_digest != Some(digest) || self.store.authentication_enabled().await?.is_some()
        {
            return Err(denied(
                "That setup code is no longer valid. Use the latest code from the server console or reload to sign in.",
            ));
        }
        Ok(())
    }

    pub(crate) async fn setup_shared(&self, code: &str) -> Result<(), ApplicationError> {
        self.verify_setup(code).await?;
        if self.policy != AuthPolicy::Guided {
            return Err(denied("The server requires authentication"));
        }
        self.store.disable_authentication().await?;
        warn_disabled();
        Ok(())
    }

    pub(crate) async fn session_user(
        &self,
        token: Option<&str>,
    ) -> Result<Option<User>, ApplicationError> {
        match token {
            Some(token) => self.store.session(token).await,
            None => Ok(None),
        }
    }

    pub(crate) async fn session(&self, token: Option<&str>) -> Result<Session, ApplicationError> {
        if self.disabled().await? {
            return Ok(Session {
                user: Some(User::shared()),
                setup_required: false,
                authentication_disabled: true,
                can_disable_authentication: false,
            });
        }
        let setup_required = self.store.authentication_enabled().await?.is_none();
        Ok(Session {
            user: self.session_user(token).await?,
            setup_required,
            authentication_disabled: false,
            can_disable_authentication: setup_required && self.policy == AuthPolicy::Guided,
        })
    }

    pub(crate) async fn start_session(
        &self,
        previous: Option<&str>,
        user: Uuid,
    ) -> Result<String, ApplicationError> {
        let token = random_token()?;
        self.store
            .start_session(user, &token, previous, SESSION_SECONDS)
            .await?;
        Ok(token)
    }

    pub(crate) async fn logout(&self, token: Option<&str>) -> Result<(), ApplicationError> {
        if let Some(token) = token {
            self.store.end_session(token).await?;
        }
        Ok(())
    }
}

fn random_token() -> Result<String, ApplicationError> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes)?;
    Ok(hex::encode(bytes))
}
