use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::models::auth::OidcClient;

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(description = "Credentials for a local Trakkin account.")]
pub struct Credentials {
    pub username: String,
    pub password: String,
}

#[derive(Serialize, ToSchema)]
#[schema(description = "The authorization URL for a single browser sign-in attempt.")]
pub struct SignInRedirect {
    pub url: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(description = "The one-time setup code printed by this server at startup.")]
pub struct VerifySetupRequest {
    pub code: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(description = "The setup code and credentials for the first administrator.")]
pub struct SetupPasswordRequest {
    pub code: String,
    pub credentials: Credentials,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(
    description = "The setup code and an OpenID Connect client. Omit the client for a server-managed provider."
)]
pub struct SetupOidcRequest {
    pub code: String,
    pub client: Option<OidcClient>,
}
