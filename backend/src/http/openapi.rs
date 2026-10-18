use axum::{Json, extract::State};
use utoipa::OpenApi;

use crate::{
    http::{
        dto::{
            connections::{
                AdapterConfigurationFieldResponse, AdapterConfigurationOptionResponse,
                AdapterSecretPatchRequest, AdapterSecretRequest, AdapterSettingRequest,
                AdapterSettingResponse, AuthenticationAccountResponse,
                AuthenticationMethodResponse, AuthenticationPromptResponse,
                AuthenticationStepResponse, ConnectionDeletionImpactResponse,
                ConnectionInspectionResponse, ConnectionResponse, ConnectionSourceResponse,
                ContinueAuthenticationRequest, CreateConnectionRequest, DeleteConnectionRequest,
                ReconfigureConnectionRequest, RenameConnectionRequest, StartAuthenticationRequest,
            },
            mappings::{
                DecideMappingRequest, ExpectedFingerprintRequest, MappingCatalogItem,
                MappingOperator, MappingPage, MappingResult, MappingSourceKind,
                MappingSourceResponse, MappingSourcesResponse, MappingStateResponse,
                OrderMappingSources, SaveMapping, SaveMappingSourceRequest,
                SetMappingSourceEnabledRequest,
            },
            providers::{
                AvailableProviderSnapshot, ChangeProviderUpdatePolicyRequest,
                InstallProviderRequest, ProviderMaintainerSnapshot, ProviderPublisher,
                ProviderReleaseCompatibility, ProviderReleaseInspectionResponse, ProviderResponse,
                ProviderSourceChecks, ProviderSourceResponse, ProviderUpdatePolicy,
                ProviderUpdateResponse, TrustProviderSourceRequest, UpdateProviderRequest,
            },
            sources::TermResponse,
            value::ScalarValueDto,
        },
        error::{ErrorResponse, FieldProblemResponse, RetryAfterResponse},
        routes::{connections, mappings, providers, sources, sync},
        state::HttpState,
    },
    storage::discovery::ConnectionDiscovery,
};

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Trakkin API",
        description = "Use the `X-Request-ID` response header to find a failed request in the server log."
    ),
    paths(
        connections::list_connections,
        connections::create_connection,
        connections::rename_connection,
        connections::reconfigure_connection,
        connections::list_connection_sources,
        connections::select_connection_sources,
        connections::get_connection_deletion_impact,
        connections::delete_connection,
        connections::inspect_connection,
        connections::start_authentication,
        connections::continue_authentication,
        connections::cancel_authentication,
        connections::start_source_discovery,
        connections::get_source_discovery,
        connections::cancel_source_discovery,
        mappings::mapping_state,
        mappings::order_mapping_sources,
        mappings::set_mapping_source_enabled,
        mappings::mapping_sources,
        mappings::create_mapping_source,
        mappings::update_mapping_source,
        mappings::delete_mapping_source,
        mappings::refresh_mapping_source,
        mappings::revert_mapping,
        mappings::query_mappings,
        mappings::save_mapping,
        mappings::decide_mapping,
        mappings::delete_mapping,
        mappings::export_local_mappings,
        providers::list_provider_sources,
        providers::trust_provider_source,
        providers::change_provider_source_trust,
        providers::change_provider_source_checks,
        providers::refresh_provider_source,
        providers::remove_provider_source,
        providers::inspect_provider_release,
        providers::list_providers,
        providers::provider_history,
        providers::rollback_provider,
        providers::install_provider,
        providers::update_provider,
        providers::change_provider_update_policy,
        providers::remove_provider,
        sources::get_catalog,
        sources::get_item,
        sources::item_mappings,
        sources::item_identifiers,
        sources::start_scan,
        sources::latest_scan,
        sources::profile,
        sync::preview,
        sync::policies,
        sync::create_policy,
        sync::update_policy,
        sync::remove_policy,
        sync::start,
        sync::runs,
        sync::run,
        sync::run_writes,
        sync::findings,
        sync::finding_items,
        sync::resolve_attempt,
        sync::review,
        sync::cancel,
        get_openapi
    ),
    components(schemas(
        ErrorResponse,
        FieldProblemResponse,
        CreateConnectionRequest,
        RenameConnectionRequest,
        DeleteConnectionRequest,
        AdapterSettingRequest,
        AdapterSettingResponse,
        AdapterSecretRequest,
        ReconfigureConnectionRequest,
        AdapterSecretPatchRequest,
        ScalarValueDto,
        ConnectionResponse,
        ConnectionSourceResponse,
        ConnectionDeletionImpactResponse,
        ConnectionInspectionResponse,
        StartAuthenticationRequest,
        ContinueAuthenticationRequest,
        AdapterConfigurationFieldResponse,
        AdapterConfigurationOptionResponse,
        AuthenticationMethodResponse,
        AuthenticationStepResponse,
        AuthenticationPromptResponse,
        AuthenticationAccountResponse,
        RetryAfterResponse,
        SaveMapping,
        DecideMappingRequest,
        ExpectedFingerprintRequest,
        MappingStateResponse,
        MappingSourceResponse,
        MappingSourcesResponse,
        MappingSourceKind,
        SaveMappingSourceRequest,
        OrderMappingSources,
        SetMappingSourceEnabledRequest,
        MappingResult,
        MappingCatalogItem,
        MappingPage,
        MappingOperator,
        TrustProviderSourceRequest,
        ProviderSourceChecks,
        ProviderPublisher,
        InstallProviderRequest,
        UpdateProviderRequest,
        ChangeProviderUpdatePolicyRequest,
        ProviderUpdatePolicy,
        AvailableProviderSnapshot,
        ProviderSourceResponse,
        ProviderReleaseCompatibility,
        ProviderMaintainerSnapshot,
        ProviderReleaseInspectionResponse,
        ProviderUpdateResponse,
        ProviderResponse,
        TermResponse,
        ConnectionDiscovery
    )),
    tags(
        (name = "providers", description = "Install and manage the programs Trakkin runs to communicate with external services."),
        (name = "connections", description = "A connection stores the settings and credentials a provider uses to discover libraries."),
        (name = "catalog", description = "Browse stored library items or request changes to a provider's tracking data."),
        (name = "mappings", description = "Mappings tell Trakkin how references from different catalogs relate to the same content."),
        (name = "synchronization", description = "Preview changes, run saved policies and review writes before delivery."),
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
pub(super) async fn get_openapi(State(state): State<HttpState>) -> Json<utoipa::openapi::OpenApi> {
    let mut api = openapi();
    if let Some(base) = state.public_url().base() {
        api.servers = Some(vec![utoipa::openapi::Server::new(base)]);
    }
    Json(api)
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
        for name in ["Signed64", "Unsigned64", "HexBytes"] {
            assert_eq!(schemas[name]["type"], "string");
            assert!(schemas[name]["pattern"].is_string());
        }
        assert_eq!(
            schemas["AdapterSecretRequest"]["properties"]["value"]["$ref"],
            "#/components/schemas/HexBytes"
        );
        assert_eq!(
            schemas["ProviderHistoryResponse"]["properties"]["generation"]["$ref"],
            "#/components/schemas/Signed64"
        );
        assert_eq!(schemas["Key"]["properties"]["value"]["type"], "string");
    }

    #[test]
    fn documents_item_encodings() {
        let document = serde_json::to_value(super::openapi()).unwrap();
        let schemas = &document["components"]["schemas"];
        assert_eq!(
            schemas["Entry"]["properties"]["item"]["$ref"],
            "#/components/schemas/Item"
        );
    }
}
