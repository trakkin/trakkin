use axum::{Json, extract::State};
use trakkin_web::Problem;
use utoipa::OpenApi;

use crate::{
    http::{
        auth::SESSION_COOKIE,
        error::{HttpError, ProviderProblem},
        routes::{
            activity, auth, callbacks, catalog, connections, images, instance, logs, mappings,
            notifications, operations, providers, setup, sync, users,
        },
        state::HttpState,
    },
    models::mappings::MappingOperator,
    storage::activity::TimelineFilter,
};

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Trakkin API",
        description = "Sign in with a local password or OpenID Connect and send the session cookie \
            with subsequent requests. Each user has a private workspace. Administrators manage \
            users, instance settings, providers, mappings and diagnostic logs.\n\n\
            With authentication disabled, everyone shares administrator access and no cookie is required.\n\n\
            Trakkin rejects cross-site writes. Use the `X-Request-ID` response header to find a failed \
            request in the diagnostic logs."
    ),
    paths(
        auth::get_session,
        auth::sign_in,
        auth::sign_out,
        auth::start_oidc,
        setup::verify_setup,
        setup::setup_password,
        setup::setup_oidc,
        setup::setup_without_authentication,
        users::list_users,
        users::create_user,
        users::update_user_access,
        users::reset_password,
        users::revoke_sessions,
        users::delete_user,
        users::get_sign_in_settings,
        users::add_password,
        users::update_password,
        users::connect_oidc,
        users::disconnect_oidc,
        instance::get_instance_settings,
        instance::get_server_overview,
        instance::check_release,
        instance::list_audit_events,
        instance::update_instance_settings,
        operations::get_operations,
        notifications::list_notifications,
        notifications::read_notifications,
        notifications::dismiss_notifications,
        notifications::update_notification,
        callbacks::get_callback_endpoint,
        connections::list_connections,
        connections::create_connection,
        connections::rename_connection,
        connections::update_connection_checks,
        connections::update_connection_configuration,
        connections::list_connection_libraries,
        connections::select_connection_libraries,
        connections::get_connection_deletion_impact,
        connections::delete_connection,
        connections::inspect_connection,
        connections::start_authentication,
        connections::continue_authentication,
        connections::cancel_authentication,
        connections::start_discovery,
        connections::get_latest_discovery,
        connections::cancel_discovery,
        logs::list_logs,
        logs::download_logs,
        logs::stream_logs,
        mappings::get_mapping_state,
        mappings::order_mapping_sources,
        mappings::update_mapping_source_enabled,
        mappings::list_mapping_sources,
        mappings::create_mapping_source,
        mappings::update_mapping_source,
        mappings::delete_mapping_source,
        mappings::refresh_mapping_source,
        mappings::revert_mapping,
        mappings::list_mappings,
        mappings::list_mapping_entries,
        mappings::list_mapping_positions,
        mappings::check_mapping,
        mappings::save_mapping,
        mappings::decide_mapping,
        mappings::delete_mapping,
        mappings::export_local_mappings,
        providers::list_provider_sources,
        providers::create_provider_source,
        providers::update_provider_source_trust,
        providers::update_provider_source_checks,
        providers::refresh_provider_source,
        providers::delete_provider_source,
        providers::inspect_provider_release,
        providers::list_providers,
        providers::list_provider_installations,
        providers::install_provider,
        providers::update_provider_release,
        providers::update_provider_policy,
        providers::delete_provider,
        catalog::list_items,
        catalog::list_item_filters,
        catalog::get_item,
        catalog::edit_item,
        catalog::list_item_locks,
        catalog::list_item_events,
        catalog::list_item_mappings,
        catalog::get_item_identifiers,
        catalog::get_identifier_settings,
        catalog::update_identifier_settings,
        catalog::lock_field,
        catalog::unlock_field,
        catalog::start_scan,
        catalog::get_latest_scan,
        catalog::get_profile,
        sync::preview_sync,
        sync::list_policies,
        sync::create_policy,
        sync::update_policy,
        sync::delete_policy,
        sync::start_run,
        sync::list_runs,
        sync::get_run,
        sync::list_run_writes,
        sync::list_findings,
        sync::list_finding_items,
        sync::resolve_write,
        sync::review_run,
        sync::start_recovery,
        catalog::list_checkpoints,
        catalog::list_item_versions,
        sync::cancel_run,
        activity::list_activity,
        activity::get_activity,
        images::get_provider_icon,
        images::get_connection_icon,
        images::get_library_icon,
        images::get_item_artwork,
        get_openapi
    ),
    components(schemas(Problem, ProviderProblem, MappingOperator, TimelineFilter)),
    tags(
        (name = "authentication", description = "Sign in, sign out and provision local accounts."),
        (name = "settings", description = "Instance settings apply to all workspaces."),
        (name = "providers", description = "Install and manage the programs Trakkin runs to communicate with external services."),
        (name = "connections", description = "A connection stores the settings and credentials a provider uses to discover libraries."),
        (name = "catalog", description = "Browse stored library items or request changes to a provider's tracking data."),
        (name = "mappings", description = "Mappings tell Trakkin how references from different catalogs relate to the same content."),
        (name = "synchronization", description = "Plan changes, run saved policies and review writes before delivery."),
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
                    Content::new(Some(Ref::from_schema_name("Problem"))),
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
            responses
                .entry("500".into())
                .or_insert_with(|| error("The server could not complete the request."));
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
}
