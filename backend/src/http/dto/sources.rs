use serde::Serialize;
use utoipa::ToSchema;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[schema(description = "A name qualified by the vocabulary that defines it.")]
pub struct TermResponse {
    pub namespace: String,
    pub name: String,
}
