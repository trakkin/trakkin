use serde::Serialize;
use trakkin_provider_sdk::ConfigurationField;
use utoipa::ToSchema;

#[derive(Serialize, ToSchema)]
pub(in crate::http) struct ProviderResponse {
    pub(in crate::http) id: String,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(in crate::http) struct ConfigurationFieldResponse {
    key: String,
    display_name: String,
    required: bool,
    secret: bool,
    placeholder: String,
}

impl From<ConfigurationField> for ConfigurationFieldResponse {
    fn from(field: ConfigurationField) -> Self {
        Self {
            key: field.key,
            display_name: field.display_name,
            required: field.required,
            secret: field.secret,
            placeholder: field.placeholder,
        }
    }
}
