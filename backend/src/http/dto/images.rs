use serde::Serialize;
use trakkin_web::PublicUrl;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::models::catalog;

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, ToSchema)]
#[schema(
    description = "Paths to the pictures of an item, by shape. A shape the provider did not supply is null."
)]
pub(crate) struct Artwork {
    #[doc = "Taller than wide, such as a poster or a cover."]
    #[schema(required = true)]
    pub portrait: Option<String>,
    #[doc = "Wider than tall, such as a backdrop or an episode still."]
    #[schema(required = true)]
    pub landscape: Option<String>,
    #[doc = "As wide as tall, such as an album cover."]
    #[schema(required = true)]
    pub square: Option<String>,
}

impl Artwork {
    pub(super) fn from_item(
        artwork: &catalog::Artwork,
        source_id: Uuid,
        item_key: &str,
        public_url: &PublicUrl,
    ) -> Self {
        let link = |key: &Option<String>, shape: &str| {
            key.as_ref().map(|_| {
                let key = hex::encode(item_key);
                public_url.path(&format!(
                    "/api/v1/sources/{source_id}/items/{key}/artwork/{shape}"
                ))
            })
        };
        Self {
            portrait: link(&artwork.portrait, "portrait"),
            landscape: link(&artwork.landscape, "landscape"),
            square: link(&artwork.square, "square"),
        }
    }
}

pub(super) fn provider_icon(provider_id: &str, public_url: &PublicUrl) -> String {
    let provider_id = provider_id.replace('/', "%2F");
    public_url.path(&format!("/api/v1/providers/{provider_id}/icon"))
}

pub(super) fn connection_icon(connection_id: Uuid, public_url: &PublicUrl) -> String {
    public_url.path(&format!("/api/v1/connections/{connection_id}/icon"))
}

pub(super) fn source_icon(source_id: Uuid, public_url: &PublicUrl) -> String {
    public_url.path(&format!("/api/v1/sources/{source_id}/icon"))
}
