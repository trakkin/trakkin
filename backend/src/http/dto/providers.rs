use serde::Serialize;
use utoipa::ToSchema;

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A provider found in the provider folder.")]
pub struct ProviderResponse {
    #[doc = "Name of the executable without its `trakkin-provider-` prefix."]
    pub provider_id: String,
}
