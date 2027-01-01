use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use url::Url;
use utoipa::ToSchema;
use uuid::Uuid;

pub const ADMIN_ID: Uuid = Uuid::from_u128(1);

#[derive(Clone, Serialize, sqlx::FromRow, ToSchema)]
#[schema(description = "The user whose data is available to this request.")]
pub struct User {
    pub id: Uuid,
    pub name: String,
    pub admin: bool,
}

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
    #[serde(with = "time::serde::timestamp::milliseconds::option")]
    #[schema(value_type = Option<i64>)]
    last_sign_in_at: Option<OffsetDateTime>,
}

pub(crate) enum AccountChange {
    ResetPassword(String),
    Disable(bool),
    RevokeSessions,
    Delete,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[schema(
    description = "An OpenID Connect client registered for this Trakkin origin. Omit the secret to retain it for the same issuer and client ID. An empty secret selects a public client."
)]
pub struct OidcClient {
    pub issuer: String,
    pub client_id: String,
    pub client_secret: Option<String>,
}

#[derive(Clone, Deserialize, Serialize, PartialEq)]
pub struct OidcSettings {
    #[serde(skip)]
    pub id: Option<Uuid>,
    pub fallback_origin: Option<String>,
    pub issuer: String,
    pub client_id: String,
    pub client_secret: Option<String>,
}

impl User {
    pub(crate) fn shared() -> Self {
        Self {
            id: ADMIN_ID,
            name: "Shared workspace".into(),
            admin: true,
        }
    }
}

impl OidcSettings {
    pub(crate) fn new(
        origin: Option<&Url>,
        issuer: String,
        client_id: String,
        client_secret: Option<String>,
    ) -> Option<Self> {
        let url = Url::parse(&issuer).ok()?;
        if !secure_endpoint(&url)
            || url.query().is_some()
            || issuer.len() > 1024
            || client_id.trim().is_empty()
        {
            return None;
        }
        Some(Self {
            id: None,
            fallback_origin: origin.map(|url| url.origin().ascii_serialization()),
            issuer,
            client_id,
            client_secret: client_secret.filter(|value| !value.is_empty()),
        })
    }
}

pub(crate) fn secure_endpoint(url: &Url) -> bool {
    url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
        && (url.scheme() == "https"
            || (url.scheme() == "http"
                && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))))
}
