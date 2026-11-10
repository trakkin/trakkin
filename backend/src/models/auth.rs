use serde::{Deserialize, Serialize};
use url::Url;
use uuid::Uuid;

pub const OWNER_ID: Uuid = Uuid::from_u128(1);

#[derive(Clone, Serialize, sqlx::FromRow)]
pub struct User {
    pub id: Uuid,
    pub name: String,
    pub admin: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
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
            id: OWNER_ID,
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
