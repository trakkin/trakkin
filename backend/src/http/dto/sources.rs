use serde::Serialize;
use trakkin_provider_sdk::common::Key;
use trakkin_web::PublicUrl;
use utoipa::ToSchema;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[schema(description = "A name qualified by the vocabulary that defines it.")]
pub struct TermResponse {
    pub namespace: String,
    pub name: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[schema(description = "A provider artwork reference with a ready-to-use download path.")]
pub struct BinaryAssetReferenceResponse {
    pub key: Key,
    pub kind: TermResponse,
    #[doc = "Use this path directly instead of rebuilding it from the provider key."]
    pub href: String,
}

pub(super) fn directory_artwork(
    public_url: &PublicUrl,
    assets: Vec<trakkin_provider_sdk::control::model::BinaryAssetReference>,
    source_id: uuid::Uuid,
    connection: bool,
) -> Vec<BinaryAssetReferenceResponse> {
    assets
        .into_iter()
        .map(|asset| {
            let key = asset.key;
            let kind = asset.kind;
            let scope = if connection { "connection" } else { "source" };
            let href = format!(
                "{}/api/v1/sources/{source_id}/artwork/{scope}/{}/{}",
                public_url.prefix(),
                hex::encode(&key.namespace),
                hex::encode(&key.value)
            );
            BinaryAssetReferenceResponse {
                key: Key::new(key.namespace, key.value),
                kind: TermResponse {
                    namespace: kind.namespace,
                    name: kind.name,
                },
                href,
            }
        })
        .collect()
}
