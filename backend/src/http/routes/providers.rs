use axum::{
    Extension, Json, Router,
    extract::State,
    http::StatusCode,
    response::IntoResponse,
    routing::{delete, get, post, put},
};
use serde::Deserialize;
use time::OffsetDateTime;
use trakkin_web::{ApiPath, JsonBody};
use uuid::Uuid;

use super::audit::{Audit, Target};
use crate::{
    http::{
        dto::providers::{
            CreateProviderSourceRequest, InstallProviderRequest, Provider, ProviderInstallation,
            ProviderReleaseInspection, ProviderSource, ProviderSourceChecks,
            UpdateProviderPolicyRequest, UpdateProviderReleaseRequest,
            UpdateProviderSourceTrustRequest,
        },
        error::{HttpError, ProviderProblem},
        state::HttpState,
    },
    models::providers::{
        ChangeProviderRelease, ChangeProviderSourceChecks, ChangeProviderSourceTrust,
        ChangeProviderUpdatePolicy, InspectProviderRelease, InstallProvider, RefreshProviderSource,
        RemoveProvider, RemoveProviderSource, TrustProviderSource,
    },
};

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Path)]
pub(super) struct ProviderPath {
    /// Installed provider ID. Encode the slash between the source UUID and published ID as `%2F`.
    provider_id: String,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Path)]
pub(super) struct SourcePath {
    /// Repository ID from `GET /api/v1/provider-sources`.
    #[param(value_type = Uuid)]
    source_id: String,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Path)]
pub(super) struct ReleasePath {
    /// Repository that lists the release.
    #[param(value_type = Uuid)]
    source_id: String,
    /// The `providerId` from `availableProviders`. Encode the slash as `%2F`.
    provider_id: String,
    /// Release version from the registry, without a leading `v`.
    version: String,
}

pub(super) fn router() -> Router<HttpState> {
    Router::new().route("/api/v1/providers", get(list_providers))
}

pub(super) fn administration(audit: &Audit) -> Router<HttpState> {
    Router::new()
        .route(
            "/api/v1/provider-sources",
            get(list_provider_sources)
                .merge(audit.track("Trusted provider source", post(create_provider_source))),
        )
        .route(
            "/api/v1/provider-sources/{source_id}",
            audit.track("Removed provider source", delete(delete_provider_source)),
        )
        .route(
            "/api/v1/provider-sources/{source_id}/trust",
            audit.track(
                "Changed provider source trust",
                put(update_provider_source_trust),
            ),
        )
        .route(
            "/api/v1/provider-sources/{source_id}/checks",
            audit.track(
                "Changed provider source checks",
                put(update_provider_source_checks),
            ),
        )
        .route(
            "/api/v1/provider-sources/{source_id}/refresh",
            audit.track("Refreshed provider source", post(refresh_provider_source)),
        )
        .route(
            "/api/v1/provider-sources/{source_id}/providers/{provider_id}/releases/{version}",
            get(inspect_provider_release),
        )
        .route(
            "/api/v1/providers",
            audit.track("Installed provider", post(install_provider)),
        )
        .route(
            "/api/v1/providers/{provider_id}",
            audit.track("Removed provider", delete(delete_provider)),
        )
        .route(
            "/api/v1/providers/{provider_id}/release",
            audit.track("Changed provider release", put(update_provider_release)),
        )
        .route(
            "/api/v1/providers/{provider_id}/update-policy",
            audit.track(
                "Changed provider update policy",
                put(update_provider_policy),
            ),
        )
        .route(
            "/api/v1/providers/{provider_id}/installations",
            get(list_provider_installations),
        )
}

#[utoipa::path(
    get, path = "/api/v1/providers/{provider_id}/installations",
    tag = "providers",
    summary = "Get provider installation history",
    description = "Lists the last 100 times a release became active, newest first. To return to one, \
        inspect that version and change the release.",
    params(ProviderPath),
    responses(
        (
            status = 200,
            description = "The releases that have been active since the provider was installed.",
            body = [ProviderInstallation]
        ),
        (status = 404, description = "The provider is not installed.", body = ProviderProblem)
    )
)]
pub(super) async fn list_provider_installations(
    State(state): State<HttpState>,
    ApiPath(path): ApiPath<ProviderPath>,
) -> Result<Json<Vec<ProviderInstallation>>, HttpError> {
    Ok(Json(
        state
            .application
            .providers
            .provider_history(path.provider_id)
            .await?
            .into_iter()
            .map(ProviderInstallation::from)
            .collect(),
    ))
}

#[utoipa::path(
    get, path = "/api/v1/provider-sources",
    tag = "providers",
    summary = "List provider registries",
    description = "Shows the releases found on the last registry check. Listing registries does not \
        contact them.",
    responses(
        (
            status = 200,
            description = "Registered repositories and their trust settings.",
            body = [ProviderSource]
        ),
        (status = 500, description = "Trakkin could not complete the registry operation.", body = ProviderProblem)
    )
)]
pub(super) async fn list_provider_sources(
    State(state): State<HttpState>,
) -> Result<Json<Vec<ProviderSource>>, HttpError> {
    Ok(Json(
        state
            .application
            .providers
            .list_provider_sources()
            .await?
            .into_iter()
            .map(ProviderSource::from)
            .collect(),
    ))
}

#[utoipa::path(
    post, path = "/api/v1/provider-sources",
    tag = "providers",
    summary = "Register a provider repository",
    description = "Set `trustExecution` only if Trakkin may run binaries from this repository. A \
        publisher, when supplied, sets a separate signature requirement.",
    request_body = CreateProviderSourceRequest,
    responses(
        (
            status = 201,
            description = "The registered source. Check `lastError` if the release list is empty.",
            body = ProviderSource
        ),
        (status = 400, description = "The repository URL, publisher or check interval is invalid.", body = ProviderProblem),
        (status = 409, description = "This repository is already registered.", body = ProviderProblem),
        (status = 500, description = "Trakkin could not complete the registry operation.", body = ProviderProblem)
    )
)]
pub(super) async fn create_provider_source(
    State(state): State<HttpState>,
    JsonBody(payload): JsonBody<CreateProviderSourceRequest>,
) -> Result<impl IntoResponse, HttpError> {
    let source = state
        .application
        .providers
        .trust_provider_source(TrustProviderSource {
            source_id: crate::random_uuid()?,
            interval_minutes: payload.interval_minutes,
            trust_execution: payload.trust_execution,
            publisher: payload.publisher.map(Into::into),
            repository_url: payload.repository_url,
            trusted_at: OffsetDateTime::now_utc(),
        })
        .await?;
    Ok((
        StatusCode::CREATED,
        Extension(Target(source.id.to_string())),
        Json(ProviderSource::from(source)),
    ))
}

#[utoipa::path(
    put, path = "/api/v1/provider-sources/{source_id}/trust",
    tag = "providers",
    summary = "Change execution trust for a repository",
    description = "Revoking trust blocks execution without uninstalling providers or deleting their \
        connections.",
    params(SourcePath),
    request_body = UpdateProviderSourceTrustRequest,
    responses(
        (status = 200, description = "The updated trust state.", body = ProviderSource),
        (status = 400, description = "The source ID or trust setting is invalid.", body = ProviderProblem),
        (status = 404, description = "No provider repository has this ID.", body = ProviderProblem),
        (status = 500, description = "Trakkin could not complete the registry operation.", body = ProviderProblem)
    )
)]
pub(super) async fn update_provider_source_trust(
    State(state): State<HttpState>,
    ApiPath(path): ApiPath<SourcePath>,
    JsonBody(body): JsonBody<UpdateProviderSourceTrustRequest>,
) -> Result<Json<ProviderSource>, HttpError> {
    let source = state
        .application
        .providers
        .change_provider_source_trust(ChangeProviderSourceTrust {
            source_id: parse_source_id(&path.source_id)?,
            trusted: body.trusted,
            changed_at: OffsetDateTime::now_utc(),
        })
        .await?;
    Ok(Json(ProviderSource::from(source)))
}

#[utoipa::path(
    put, path = "/api/v1/provider-sources/{source_id}/checks",
    tag = "providers",
    summary = "Configure automatic checks for a provider source",
    description = "Save a source's check interval independently of execution trust and provider installation policies.",
    params(SourcePath),
    request_body = ProviderSourceChecks,
    responses(
        (status = 200, description = "The source with its saved schedule.", body = ProviderSource),
        (status = 400, description = "The source ID or check interval is invalid.", body = ProviderProblem),
        (status = 404, description = "No provider repository has this ID.", body = ProviderProblem),
        (status = 500, description = "Trakkin could not save the schedule.", body = ProviderProblem)
    )
)]
pub(super) async fn update_provider_source_checks(
    State(state): State<HttpState>,
    ApiPath(path): ApiPath<SourcePath>,
    JsonBody(checks): JsonBody<ProviderSourceChecks>,
) -> Result<Json<ProviderSource>, HttpError> {
    let source = state
        .application
        .providers
        .change_provider_source_checks(ChangeProviderSourceChecks {
            source_id: parse_source_id(&path.source_id)?,
            interval_minutes: checks.interval_minutes,
        })
        .await?;
    Ok(Json(ProviderSource::from(source)))
}

#[utoipa::path(
    post, path = "/api/v1/provider-sources/{source_id}/refresh",
    tag = "providers",
    summary = "Check a registry for releases",
    description = "Refreshes the release list and checks installed providers for updates. Providers set \
        to automatic updates may switch to a verified newer release.",
    params(SourcePath),
    responses(
        (status = 200, description = "The source after the registry check.", body = ProviderSource),
        (status = 400, description = "Expected a registry UUID.", body = ProviderProblem),
        (status = 404, description = "No provider repository has this ID.", body = ProviderProblem),
        (status = 409, description = "The source cannot be refreshed in its current state.", body = ProviderProblem),
        (
            status = 502,
            description = "The registry check failed or returned invalid release data.",
            body = ProviderProblem
        )
    )
)]
pub(super) async fn refresh_provider_source(
    State(state): State<HttpState>,
    ApiPath(path): ApiPath<SourcePath>,
) -> Result<Json<ProviderSource>, HttpError> {
    let source_id = parse_source_id(&path.source_id)?;
    let source = state
        .application
        .providers
        .refresh_provider_source(RefreshProviderSource {
            source_id,
            checked_at: OffsetDateTime::now_utc(),
        })
        .await?;
    Ok(Json(ProviderSource::from(source)))
}

#[utoipa::path(
    delete, path = "/api/v1/provider-sources/{source_id}",
    tag = "providers",
    summary = "Remove a provider repository",
    description = "Uninstall providers from this source first. Removing a source does not delete \
        artifacts from the registry.",
    params(SourcePath),
    responses(
        (status = 204, description = "The repository is no longer registered."),
        (status = 400, description = "Expected a registry UUID.", body = ProviderProblem),
        (status = 404, description = "No provider repository has this ID.", body = ProviderProblem),
        (status = 409, description = "Installed providers still depend on this source.", body = ProviderProblem),
        (status = 500, description = "Trakkin could not complete the registry operation.", body = ProviderProblem)
    )
)]
pub(super) async fn delete_provider_source(
    State(state): State<HttpState>,
    ApiPath(path): ApiPath<SourcePath>,
) -> Result<StatusCode, HttpError> {
    let source_id = parse_source_id(&path.source_id)?;
    state
        .application
        .providers
        .remove_provider_source(RemoveProviderSource { source_id })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get, path = "/api/v1/provider-sources/{source_id}/providers/{provider_id}/releases/{version}",
    tag = "providers",
    summary = "Inspect a provider release",
    description = "Resolves the version tag and checks the release for this host. Review \
        `compatibility` and `verificationError` before passing `indexDigest` to install or switch to it.",
    params(ReleasePath),
    responses(
        (
            status = 200,
            description = "Release metadata and the digest of the inspected index.",
            body = ProviderReleaseInspection
        ),
        (status = 400, description = "The source, provider ID or version is invalid.", body = ProviderProblem),
        (status = 404, description = "The requested source or release was not found.", body = ProviderProblem),
        (status = 502, description = "The registry returned invalid release data.", body = ProviderProblem),
        (status = 503, description = "The provider is unavailable.", body = ProviderProblem)
    )
)]
pub(super) async fn inspect_provider_release(
    State(state): State<HttpState>,
    ApiPath(path): ApiPath<ReleasePath>,
) -> Result<Json<ProviderReleaseInspection>, HttpError> {
    let inspection = state
        .application
        .providers
        .inspect_provider_release(InspectProviderRelease {
            source_id: parse_source_id(&path.source_id)?,
            provider_id: path.provider_id,
            version: path.version,
        })
        .await?;
    Ok(Json(ProviderReleaseInspection::from(inspection)))
}

#[utoipa::path(
    get, path = "/api/v1/providers",
    tag = "providers",
    summary = "List installed providers",
    description = "Shows the active release of each provider. To see releases that are available but \
        not installed, list provider registries instead.",
    responses(
        (status = 200, description = "Installed providers and any known updates.", body = [Provider]),
        (status = 500, description = "Trakkin could not complete the registry operation.", body = ProviderProblem)
    )
)]
pub(super) async fn list_providers(
    State(state): State<HttpState>,
) -> Result<Json<Vec<Provider>>, HttpError> {
    Ok(Json(
        state
            .application
            .providers
            .list_providers()
            .await?
            .into_iter()
            .map(|provider| Provider::new(provider, state.public_url()))
            .collect(),
    ))
}

#[utoipa::path(
    post, path = "/api/v1/providers",
    tag = "providers",
    summary = "Install a provider",
    description = "Use the version and index digest from the same inspection. Trakkin fetches the \
        pinned release and starts it to check the provider before activation.",
    request_body = InstallProviderRequest,
    responses(
        (status = 201, description = "The installed provider.", body = Provider),
        (status = 400, description = "The release selection is invalid.", body = ProviderProblem),
        (status = 404, description = "The source or release was not found for this platform.", body = ProviderProblem),
        (
            status = 409,
            description = "The provider is already installed or the source cannot be used.",
            body = ProviderProblem
        ),
        (status = 500, description = "Trakkin could not complete the registry operation.", body = ProviderProblem),
        (
            status = 502,
            description = "The provider artifact failed validation or could not start.",
            body = ProviderProblem
        )
    )
)]
pub(super) async fn install_provider(
    State(state): State<HttpState>,
    JsonBody(payload): JsonBody<InstallProviderRequest>,
) -> Result<impl IntoResponse, HttpError> {
    let provider = state
        .application
        .providers
        .install_provider(InstallProvider {
            artifact_id: crate::random_uuid()?,
            source_id: payload.source_id,
            provider_id: payload.provider_id,
            version: payload.version,
            index_digest: payload.index_digest,
            update_policy: payload.update_policy.into(),
            installed_at: OffsetDateTime::now_utc(),
        })
        .await?;
    Ok((
        StatusCode::CREATED,
        Extension(Target(format!(
            "{} {}",
            provider.name.as_deref().unwrap_or(&provider.provider_id),
            provider.version
        ))),
        Json(Provider::new(provider, state.public_url())),
    ))
}

#[utoipa::path(
    put, path = "/api/v1/providers/{provider_id}/release",
    tag = "providers",
    summary = "Change the active provider release",
    description = "Switches to a newer or older release. Inspect the target first, or use \
        `previousRelease` from the provider. The digest identifies the exact index to install, even \
        if the version tag moves. Trakkin checks the release against existing connections before \
        switching. Switching to an older version sets the update policy to manual. Unpin the \
        provider first.",
    params(ProviderPath),
    request_body = UpdateProviderReleaseRequest,
    responses(
        (status = 200, description = "The provider after activation.", body = Provider),
        (status = 400, description = "The release selection is invalid.", body = ProviderProblem),
        (status = 404, description = "The provider is not installed or the release was not found.", body = ProviderProblem),
        (
            status = 409,
            description = "The provider is pinned, the release is already active or an existing connection cannot use it.",
            body = ProviderProblem
        ),
        (status = 500, description = "Trakkin could not complete the registry operation.", body = ProviderProblem),
        (
            status = 502,
            description = "Trakkin could not verify or start the candidate release.",
            body = ProviderProblem
        )
    )
)]
pub(super) async fn update_provider_release(
    State(state): State<HttpState>,
    ApiPath(path): ApiPath<ProviderPath>,
    JsonBody(payload): JsonBody<UpdateProviderReleaseRequest>,
) -> Result<Json<Provider>, HttpError> {
    let provider = state
        .application
        .providers
        .change_provider_release(ChangeProviderRelease {
            provider_id: path.provider_id,
            artifact_id: crate::random_uuid()?,
            version: payload.version,
            index_digest: payload.index_digest,
            changed_at: OffsetDateTime::now_utc(),
        })
        .await?;
    Ok(Json(Provider::new(provider, state.public_url())))
}

#[utoipa::path(
    put, path = "/api/v1/providers/{provider_id}/update-policy",
    tag = "providers",
    summary = "Change how a provider receives updates",
    description = "Enabling automatic updates can trigger an update immediately. If the update fails, \
        the new policy may already be in effect.",
    params(ProviderPath),
    request_body = UpdateProviderPolicyRequest,
    responses(
        (status = 200, description = "The provider with the saved update policy.", body = Provider),
        (status = 400, description = "The selected policy is invalid.", body = ProviderProblem),
        (status = 404, description = "The provider is not installed.", body = ProviderProblem),
        (status = 500, description = "Trakkin could not complete the registry operation.", body = ProviderProblem),
        (status = 502, description = "A pending update failed after the policy was saved.", body = ProviderProblem)
    )
)]
pub(super) async fn update_provider_policy(
    State(state): State<HttpState>,
    ApiPath(path): ApiPath<ProviderPath>,
    JsonBody(payload): JsonBody<UpdateProviderPolicyRequest>,
) -> Result<Json<Provider>, HttpError> {
    let provider = state
        .application
        .providers
        .change_provider_update_policy(ChangeProviderUpdatePolicy {
            provider_id: path.provider_id,
            update_policy: payload.update_policy.into(),
            updated_at: OffsetDateTime::now_utc(),
        })
        .await?;
    Ok(Json(Provider::new(provider, state.public_url())))
}

#[utoipa::path(
    delete, path = "/api/v1/providers/{provider_id}",
    tag = "providers",
    summary = "Uninstall a provider",
    description = "Remove dependent connections first. The provider repository stays registered.",
    params(ProviderPath),
    responses(
        (status = 204, description = "The provider is uninstalled."),
        (status = 404, description = "The provider is not installed.", body = ProviderProblem),
        (status = 409, description = "A connection still uses this provider.", body = ProviderProblem),
        (status = 500, description = "Trakkin could not complete the registry operation.", body = ProviderProblem)
    )
)]
pub(super) async fn delete_provider(
    State(state): State<HttpState>,
    ApiPath(path): ApiPath<ProviderPath>,
) -> Result<StatusCode, HttpError> {
    state
        .application
        .providers
        .remove_provider(RemoveProvider {
            provider_id: path.provider_id,
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

fn parse_source_id(value: &str) -> Result<Uuid, HttpError> {
    Uuid::parse_str(value).map_err(|_| {
        HttpError::invalid_field(
            "sourceId",
            "invalid_uuid",
            "provider source ID must be a UUID",
        )
    })
}
