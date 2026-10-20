use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{models::auth, services::auth as service};

#[derive(Clone, Serialize, ToSchema)]
#[schema(description = "The signed-in user.")]
pub(crate) struct User {
    pub id: Uuid,
    pub name: String,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "The current account, if signed in, and whether Trakkin still needs to be set up."
)]
pub(crate) struct Session {
    user: Option<User>,
    setup_required: bool,
    authentication_disabled: bool,
    can_disable_authentication: bool,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(description = "The username and password to sign in with.")]
pub struct Credentials {
    pub username: String,
    pub password: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(description = "The one-time setup code printed by this server at startup.")]
pub struct SetupCode {
    pub code: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(description = "The setup code and credentials for the administrator.")]
pub struct SetupPassword {
    pub code: String,
    pub credentials: Credentials,
}

impl From<auth::User> for User {
    fn from(source: auth::User) -> Self {
        Self {
            id: source.id,
            name: source.name,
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
        }
    }
}
