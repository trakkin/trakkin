mod oidc;
mod password;

use serde::Serialize;
use sha2::{Digest, Sha256};
use trakkin_web::PublicUrl;
use uuid::Uuid;

use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::auth::{Account, AccountChange, OidcSettings, User},
    storage::auth::{ActiveSession, AuthStore},
};

pub(crate) use crate::storage::auth::SessionSource;
pub(crate) use oidc::{Authorization, FLOW_SECONDS, OIDC_CALLBACK, OidcOutcome, SignInSettings};

#[derive(Default)]
pub struct AuthConfig {
    pub policy: AuthPolicy,
    pub provider: Option<OidcSettings>,
    pub admin: Option<InitialAdmin>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum AuthPolicy {
    #[default]
    Guided,
    Required,
    Disabled,
}

pub enum InitialAdmin {
    Password { username: String, password: String },
    Oidc { issuer: String, subject: String },
}

pub struct AuthService {
    store: AuthStore,
    policy: AuthPolicy,
    pub(crate) public_url: PublicUrl,
    managed: Option<OidcSettings>,
    setup_digest: Option<[u8; 32]>,
    attempts: password::Attempts,
    oidc: oidc::Oidc,
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "The current account, if signed in, and available sign-in methods.")]
pub struct Session {
    pub(crate) user: Option<User>,
    pub(crate) setup_required: bool,
    pub(crate) authentication_disabled: bool,
    pub(crate) can_disable_authentication: bool,
    pub(crate) password: bool,
    pub(crate) oidc: bool,
}

fn denied(message: &str) -> ApplicationError {
    ApplicationError::new(ApplicationErrorCode::AccessDenied, message)
}

fn invalid(message: &str) -> ApplicationError {
    ApplicationError::new(ApplicationErrorCode::InvalidRequest, message)
}

fn warn_disabled() {
    tracing::warn!(
        "Authentication is disabled. Anyone who can reach Trakkin has administrator access to the shared workspace."
    );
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
            managed: config.provider,
            setup_digest: None,
            attempts: password::Attempts::default(),
            oidc: oidc::Oidc::new()?,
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
        let result = match admin {
            InitialAdmin::Password { username, password } => {
                self.create_admin(&username, password).await
            }
            InitialAdmin::Oidc { issuer, subject } => {
                self.setup_external(&issuer, &subject, None).await
            }
        };
        match result {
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

    pub(crate) async fn current_user(
        &self,
        token: Option<&str>,
    ) -> Result<Option<User>, ApplicationError> {
        if self.disabled().await? {
            return Ok(Some(User::shared()));
        }
        self.session_user(token).await
    }

    pub(crate) async fn session_user(
        &self,
        token: Option<&str>,
    ) -> Result<Option<User>, ApplicationError> {
        match token {
            Some(token) => Ok(self
                .store
                .session(token, false)
                .await?
                .map(|session| session.user)),
            None => Ok(None),
        }
    }

    pub(crate) async fn authorize(
        &self,
        token: &str,
        active: bool,
    ) -> Result<Option<ActiveSession>, ApplicationError> {
        self.store.session(token, active).await
    }

    pub(crate) async fn session(&self, token: Option<&str>) -> Result<Session, ApplicationError> {
        if self.disabled().await? {
            return Ok(Session {
                user: Some(User::shared()),
                setup_required: false,
                authentication_disabled: true,
                can_disable_authentication: false,
                password: false,
                oidc: false,
            });
        }
        let options = self.store.sign_in_options().await?;
        Ok(Session {
            user: self.session_user(token).await?,
            setup_required: options.setup_required,
            authentication_disabled: false,
            can_disable_authentication: options.setup_required && self.policy == AuthPolicy::Guided,
            password: options.password,
            oidc: self.managed.is_some() || options.oidc,
        })
    }

    pub(crate) async fn start_session(
        &self,
        previous: Option<&str>,
        user: Uuid,
        source: SessionSource,
    ) -> Result<(String, Option<i64>), ApplicationError> {
        let token = random_token()?;
        let lifetime = self
            .store
            .start_session(user, &token, previous, source)
            .await?;
        Ok((token, lifetime))
    }

    pub(crate) async fn accounts(&self) -> Result<Vec<Account>, ApplicationError> {
        self.store.accounts().await
    }

    pub(crate) async fn change_account(
        &self,
        user: Uuid,
        change: AccountChange,
    ) -> Result<Vec<Uuid>, ApplicationError> {
        self.store.change_account(user, change).await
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
