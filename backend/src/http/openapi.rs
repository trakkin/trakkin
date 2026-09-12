use axum::Json;
use utoipa::OpenApi;

use crate::http::routes::{connections, mappings, providers, sources, sync};

#[derive(OpenApi)]
#[openapi(
    info(title = "Trakkin API"),
    paths(
        providers::list_providers,
        providers::describe_provider,
        connections::list_connections,
        connections::create_connection,
        connections::rename_connection,
        connections::get_configuration,
        connections::reconfigure_connection,
        connections::delete_connection,
        connections::list_sources,
        connections::discover_sources,
        mappings::list_mapping_sources,
        mappings::add_mapping_source,
        mappings::remove_mapping_source,
        mappings::check_mapping_source,
        sources::get_source,
        sources::list_items,
        sources::get_item,
        sources::start_scan,
        sources::latest_scan,
        sync::list_policies,
        sync::create_policy,
        sync::update_policy,
        sync::delete_policy,
        sync::list_runs,
        sync::start_run,
        sync::get_run,
        sync::list_writes,
        sync::review_write,
        sync::list_unmatched,
        sync::apply_run,
        sync::cancel_run,
        get_openapi
    ),
    tags(
        (name = "providers", description = "Programs that connect Trakkin to a service."),
        (name = "connections", description = "Accounts on a service and the libraries they offer."),
        (name = "catalog", description = "What Trakkin found in a library."),
        (name = "mappings", description = "Mappings tell Trakkin how references from different catalogs relate to the same content."),
        (name = "synchronization", description = "Copying progress from one library to another."),
        (name = "contract", description = "The machine-readable API definition for this instance.")
    )
)]
struct ApiDocument;

struct OpenApiDocumentResponse;

pub fn openapi() -> utoipa::openapi::OpenApi {
    ApiDocument::openapi()
}

#[utoipa::path(
    get, path = "/api/v1/openapi.json",
    tag = "contract",
    summary = "Download the OpenAPI document",
    description = "Use this endpoint to check the request and response formats supported by the running \
        server.",
    responses(
        (status = 200, description = "The OpenAPI document as JSON.", body = OpenApiDocumentResponse)
    )
)]
pub(super) async fn get_openapi() -> Json<utoipa::openapi::OpenApi> {
    Json(openapi())
}

impl utoipa::PartialSchema for OpenApiDocumentResponse {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        use utoipa::openapi::schema::{AdditionalProperties, ObjectBuilder};

        ObjectBuilder::new()
            .description(Some(
                "An OpenAPI document with paths and component schemas for this build.",
            ))
            .additional_properties(Some(AdditionalProperties::FreeForm(true)))
            .into()
    }
}

impl utoipa::ToSchema for OpenApiDocumentResponse {}

#[cfg(test)]
mod tests {
    use trakkin_fixtures::assert_openapi;

    #[test]
    fn clients_can_resolve_every_reference() {
        assert_openapi(&serde_json::to_value(super::openapi()).unwrap());
    }

    #[test]
    fn documents_exact_scalar_encodings() {
        let document = serde_json::to_value(super::openapi()).unwrap();
        let schemas = &document["components"]["schemas"];
        assert_eq!(schemas["Signed64"]["type"], "string");
        assert!(schemas["Signed64"]["pattern"].is_string());
    }
}
