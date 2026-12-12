use axum::{Json, extract::State};
use utoipa::OpenApi;

use crate::{
    http::{
        auth::SESSION_COOKIE,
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
            logs::{LogEntryResponse, LogPageResponse},
            mappings::{
                CheckMappingRequest, DecideMappingRequest, ExpectedFingerprintRequest,
                MappingCatalogItem, MappingCheck, MappingDiagnostic, MappingEntry, MappingField,
                MappingFieldRole, MappingIdentifier, MappingOperator, MappingPage, MappingPart,
                MappingPosition, MappingPositions, MappingResult, MappingSourceKind,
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
            sources::{BinaryAssetReferenceResponse, TermResponse},
            value::ScalarValueDto,
        },
        error::{ErrorResponse, FieldProblemResponse, HttpError, RetryAfterResponse},
        routes::{
            accounts, activity, auth, callbacks, connections, instance, logs, mappings,
            notifications, operations, providers, setup, sources, sync,
        },
        state::HttpState,
    },
    storage::discovery::ConnectionDiscovery,
};

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Trakkin API",
        description = "Sign in with a local password or OpenID Connect and send the session cookie \
            with subsequent requests. Each user has a private workspace. Administrators manage \
            accounts, instance settings, providers, mappings and diagnostic logs.\n\n\
            With authentication disabled, everyone shares administrator access and no cookie is required.\n\n\
            Trakkin rejects cross-site writes. Use the `X-Request-ID` response header to find a failed \
            request in the diagnostic logs."
    ),
    paths(
        auth::session,
        auth::login,
        auth::logout,
        auth::start_oidc,
        setup::verify_setup,
        setup::setup_password,
        setup::setup_oidc,
        setup::setup_without_authentication,
        accounts::list_users,
        accounts::create_user,
        accounts::set_user_access,
        accounts::reset_password,
        accounts::revoke_sessions,
        accounts::delete_user,
        accounts::sign_in_settings,
        accounts::add_password,
        accounts::change_password,
        accounts::connect_oidc,
        accounts::disconnect_oidc,
        instance::instance_settings,
        instance::server_overview,
        instance::latest_release,
        instance::list_backups,
        instance::start_backup,
        instance::audit_history,
        instance::update_instance_settings,
        operations::get_operations,
        notifications::list,
        notifications::read,
        notifications::clear,
        notifications::act,
        callbacks::get_callback_endpoint,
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
        logs::list_logs,
        logs::download_logs,
        logs::stream_logs,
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
        mappings::mapping_entries,
        mappings::mapping_positions,
        mappings::check_mapping,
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
        sources::catalog_filters,
        sources::get_item,
        sources::edit_item,
        sources::item_locks,
        sources::item_events,
        sources::item_mappings,
        sources::item_identifiers,
        sources::identifier_settings,
        sources::set_identifier_settings,
        sources::set_lock,
        sources::remove_lock,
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
        sync::recover,
        sources::checkpoints,
        sources::versions,
        sync::cancel,
        activity::list_activity,
        activity::get_activity,
        sources::get_binary_asset,
        sources::get_directory_artwork,
        get_openapi
    ),
    components(schemas(
        crate::storage::activity::TimelineFilter,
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
        LogPageResponse,
        LogEntryResponse,
        CheckMappingRequest,
        MappingCheck,
        MappingDiagnostic,
        MappingEntry,
        MappingIdentifier,
        MappingPart,
        MappingField,
        MappingFieldRole,
        MappingPositions,
        MappingPosition,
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
        BinaryAssetReferenceResponse,
        ConnectionDiscovery
    )),
    tags(
        (name = "authentication", description = "Sign in, sign out and provision local accounts."),
        (name = "settings", description = "Instance settings apply to all workspaces."),
        (name = "providers", description = "Install and manage the programs Trakkin runs to communicate with external services."),
        (name = "connections", description = "A connection stores the settings and credentials a provider uses to discover libraries."),
        (name = "catalog", description = "Browse stored library items or request changes to a provider's tracking data."),
        (name = "mappings", description = "Mappings tell Trakkin how references from different catalogs relate to the same content."),
        (name = "synchronization", description = "Preview changes, run saved policies and review writes before delivery."),
        (name = "activity", description = "The workspace timeline records observations and the decisions Trakkin made from them."),
        (name = "operations", description = "Check scan progress and outstanding work for each library."),
        (name = "notifications", description = "Read or dismiss notices for the current workspace and the instance."),
        (name = "logs", description = "Diagnostic logs cover the entire instance. Use activity for a single workspace's history."),
        (name = "contract", description = "The machine-readable API definition for this instance.")
    )
)]
struct ApiDocument;

struct OpenApiDocumentResponse;

pub fn openapi() -> utoipa::openapi::OpenApi {
    document(true)
}

fn document(authentication_enabled: bool) -> utoipa::openapi::OpenApi {
    use utoipa::openapi::{
        Content, Ref, RefOr,
        response::ResponseBuilder,
        schema::Schema,
        security::{ApiKey, ApiKeyValue, SecurityRequirement, SecurityScheme},
    };

    let mut document = ApiDocument::openapi();
    if let Some(RefOr::T(Schema::Object(date))) = document
        .components
        .as_mut()
        .and_then(|components| components.schemas.get_mut("CalendarDate"))
    {
        date.additional_properties = None;
    }
    if authentication_enabled {
        document.components.as_mut().unwrap().add_security_scheme(
            "session",
            SecurityScheme::ApiKey(ApiKey::Cookie(ApiKeyValue::new(SESSION_COOKIE))),
        );
    } else {
        document.paths.paths.retain(|url, _| {
            url == "/api/v1/auth/session"
                || !(url.starts_with("/api/v1/auth/")
                    || url.starts_with("/api/v1/users")
                    || url.starts_with("/api/v1/settings/sign-in"))
        });
    }
    let error = |description: &str| {
        RefOr::T(
            ResponseBuilder::new()
                .description(description)
                .content(
                    "application/json",
                    Content::new(Some(Ref::from_schema_name("ErrorResponse"))),
                )
                .build(),
        )
    };
    for (url, path) in &mut document.paths.paths {
        let private = authentication_enabled
            && !url.starts_with("/api/v1/auth/")
            && url != "/api/v1/openapi.json";
        for (write, operation) in [
            (false, &mut path.get),
            (true, &mut path.put),
            (true, &mut path.post),
            (true, &mut path.delete),
            (true, &mut path.patch),
        ] {
            let Some(operation) = operation else { continue };
            let responses = &mut operation.responses.responses;
            if private {
                operation.security = Some(vec![SecurityRequirement::new(
                    "session",
                    Vec::<String>::new(),
                )]);
                responses
                    .entry("401".into())
                    .or_insert_with(|| error("Sign in to continue."));
            }
            if write || private {
                responses.entry("403".into()).or_insert_with(|| {
                    error("Insufficient permissions or invalid request origin.")
                });
            }
        }
    }
    document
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
pub(super) async fn get_openapi(
    State(state): State<HttpState>,
) -> Result<Json<utoipa::openapi::OpenApi>, HttpError> {
    let mut api = document(!state.application.auth.disabled().await?);
    if let Some(base) = state.public_url().base() {
        api.servers = Some(vec![utoipa::openapi::Server::new(base)]);
    }
    Ok(Json(api))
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
    use serde_json::json;
    use trakkin_fixtures::assert_openapi;

    #[test]
    fn clients_can_resolve_both_authentication_modes() {
        let signed_in = serde_json::to_value(super::document(true)).unwrap();
        let open = serde_json::to_value(super::document(false)).unwrap();
        assert_openapi(&signed_in);
        assert_openapi(&open);
        let login = &signed_in["paths"]["/api/v1/auth/login"]["post"];
        assert!(login.is_object());
        assert!(login.get("security").is_none());
        assert!(open["paths"].get("/api/v1/auth/login").is_none());
        for endpoint in ["connections", "mappings", "logs", "providers"] {
            let path = format!("/api/v1/{endpoint}");
            let private = &signed_in["paths"][&path]["get"];
            assert_eq!(private["security"], json!([{"session": []}]));
            assert!(private["responses"]["401"].is_object());
            let public = &open["paths"][&path]["get"];
            assert_eq!(public["operationId"], private["operationId"]);
            assert!(public.get("security").is_none());
        }
    }

    #[test]
    fn documents_exact_scalar_encodings_and_binary_asset_bodies() {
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
        assert_eq!(schemas["BinaryAssetBody"]["format"], "binary");
    }

    #[test]
    fn documents_item_and_opaque_diagnostic_encodings() {
        let document = serde_json::to_value(super::openapi()).unwrap();
        let schemas = &document["components"]["schemas"];
        assert_eq!(
            schemas["Entry"]["properties"]["item"]["$ref"],
            "#/components/schemas/Item"
        );
        let opaque_json = "#/components/schemas/OpaqueJson";
        assert_eq!(schemas["OpaqueJson"]["type"], "string");
        assert_eq!(
            schemas["LogEntryResponse"]["properties"]["fields"]["additionalProperties"]["$ref"],
            opaque_json
        );
    }
}
