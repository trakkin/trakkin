use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{models::auth, services::auth as service};

#[derive(Clone, Serialize, ToSchema)]
#[schema(description = "The user whose data is available to this request.")]
pub(crate) struct User {
    pub id: Uuid,
    pub name: String,
    pub admin: bool,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[schema(
    description = "An OpenID Connect client registered for this Trakkin origin. Omit the secret to retain it for the same issuer and client ID. An empty secret selects a public client."
)]
pub(crate) struct OidcClient {
    pub issuer: String,
    pub client_id: String,
    pub client_secret: Option<String>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "The current account, if signed in, and available sign-in methods.")]
pub(crate) struct Session {
    user: Option<User>,
    setup_required: bool,
    authentication_disabled: bool,
    can_disable_authentication: bool,
    password: bool,
    oidc: bool,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(description = "Credentials for a local Trakkin account.")]
pub struct Credentials {
    pub username: String,
    pub password: String,
}

#[derive(Serialize, ToSchema)]
#[schema(description = "The authorization URL for a single browser sign-in attempt.")]
pub struct LoginRedirect {
    pub url: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(description = "The one-time setup code printed by this server at startup.")]
pub struct SetupCode {
    pub code: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(description = "The setup code and credentials for the first administrator.")]
pub struct SetupPassword {
    pub code: String,
    pub credentials: Credentials,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(
    description = "The setup code and an OpenID Connect client. Omit the client for a server-managed provider."
)]
pub struct SetupOidc {
    pub code: String,
    pub client: Option<OidcClient>,
}

impl From<auth::User> for User {
    fn from(source: auth::User) -> Self {
        Self {
            id: source.id,
            name: source.name,
            admin: source.admin,
        }
    }
}

impl From<OidcClient> for auth::OidcClient {
    fn from(source: OidcClient) -> Self {
        Self {
            issuer: source.issuer,
            client_id: source.client_id,
            client_secret: source.client_secret,
        }
    }
}

impl From<service::Session> for Session {
    fn from(source: service::Session) -> Self {
        Self {
            user: source.user.map(Into::into),
            setup_required: source.setup_required,
            authentication_disabled: source.authentication_disabled,
            can_disable_authentication: source.can_disable_authentication,
            password: source.password,
            oidc: source.oidc,
        }
    }
}
