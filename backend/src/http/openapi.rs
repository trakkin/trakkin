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
        sources::get_source,
        sources::list_items,
        sources::get_item,
        sources::start_scan,
        sources::latest_scan,
        mappings::list_mapping_sources,
        mappings::add_mapping_source,
        mappings::remove_mapping_source,
        mappings::check_mapping_source,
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
    ),
    tags(
        (name = "providers", description = "Programs that connect Trakkin to a service."),
        (name = "connections", description = "Accounts on a service and the libraries they offer."),
        (name = "catalog", description = "What Trakkin found in a library."),
        (name = "synchronization", description = "Copying progress from one library to another.")
    )
)]
struct ApiDocument;

pub fn openapi() -> utoipa::openapi::OpenApi {
    ApiDocument::openapi()
}

pub(super) async fn get_openapi() -> Json<utoipa::openapi::OpenApi> {
    Json(openapi())
}
