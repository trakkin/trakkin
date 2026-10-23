use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    routing::{delete, get, post, put},
};
use serde::Deserialize;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    http::{
        dto::{
            providers::{
                ChangeProviderSourceTrustRequest, ChangeProviderUpdatePolicyRequest,
                InstallProviderRequest, ProviderHistoryResponse, ProviderReleaseInspectionResponse,
                ProviderResponse, ProviderSourceChecks, ProviderSourceResponse,
                TrustProviderSourceRequest, UpdateProviderRequest,
            },
            scalars::Signed64,
        },
        error::{ErrorResponse, HttpError},
        state::HttpState,
    },
    models::providers::{
        ChangeProviderSourceChecks, ChangeProviderSourceTrust, ChangeProviderUpdatePolicy,
        InspectProviderRelease, InstallProvider, RefreshProviderSource, RemoveProvider,
        RemoveProviderSource, RollbackProvider, TrustProviderSource, UpdateProvider,
    },
};

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "Select a retained installation using the latest deployment history.")]
pub(super) struct RollbackProviderRequest {
    #[doc = "The installation to reactivate."]
    retained_artifact_id: Uuid,
    #[doc = "Reject the rollback if the active deployment has changed since this generation."]
    expected_generation: Signed64,
    #[doc = "Supply only for operator recovery. The trimmed reason must be 8 to 1,024 bytes with no control characters."]
    recovery_reason: Option<String>,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Path)]
pub(super) struct ProviderPath {
    #[doc = "Installed provider ID. Encode the slash between the source UUID and published ID as `%2F`."]
    provider_id: String,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Path)]
pub(super) struct SourcePath {
    #[doc = "Repository ID from `GET /api/v1/provider-sources`."]
    #[param(value_type = Uuid)]
    source_id: String,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Path)]
pub(super) struct ReleasePath {
    #[doc = "Repository that lists the release."]
    #[param(value_type = Uuid)]
    source_id: String,
    #[doc = "The `providerId` from `availableProviders`. Encode the slash as `%2F`."]
    provider_id: String,
    #[doc = "Release version from the registry, without a leading `v`."]
    version: String,
}

pub(super) fn router() -> Router<HttpState> {
    Router::new().route("/api/v1/providers", get(list_providers))
}

pub(super) fn administration(audit: &super::audit::Audit) -> Router<HttpState> {
    Router::new()
        .route(
            "/api/v1/provider-sources",
            get(list_provider_sources)
                .merge(audit.track("Trusted provider source", post(trust_provider_source))),
        )
        .route(
            "/api/v1/provider-sources/{source_id}",
            audit.track("Removed provider source", delete(remove_provider_source)),
        )
        .route(
            "/api/v1/provider-sources/{source_id}/trust",
            audit.track(
                "Changed provider source trust",
                put(change_provider_source_trust),
            ),
        )
        .route(
            "/api/v1/provider-sources/{source_id}/checks",
            audit.track(
                "Changed provider source checks",
                put(change_provider_source_checks),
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
            audit.track("Removed provider", delete(remove_provider)),
        )
        .route(
            "/api/v1/providers/{provider_id}/update",
            audit.track("Updated provider", post(update_provider)),
        )
        .route(
            "/api/v1/providers/{provider_id}/update-policy",
            audit.track(
                "Changed provider update policy",
                put(change_provider_update_policy),
            ),
        )
        .route(
            "/api/v1/providers/{provider_id}/history",
            get(provider_history),
        )
        .route(
            "/api/v1/providers/{provider_id}/rollback",
            audit.track("Rolled back provider", post(rollback_provider)),
        )
}

#[utoipa::path(
    get, path = "/api/v1/providers/{provider_id}/history",
    tag = "providers",
    summary = "Get provider installation history",
    description = "Use `generation` and a retained artifact ID from this response to request a \
        rollback.",
    params(ProviderPath),
    responses(
        (
            status = 200,
            description = "The active deployment, retained installations and past activations.",
            body = ProviderHistoryResponse
        ),
        (status = 404, description = "The provider is not installed.", body = ErrorResponse)
    )
)]
pub(super) async fn provider_history(
    State(state): State<HttpState>,
    Path(path): Path<ProviderPath>,
) -> Result<Json<ProviderHistoryResponse>, HttpError> {
    Ok(Json(
        state
            .application
            .providers
            .provider_history(path.provider_id)
            .await?
            .into(),
    ))
}

#[utoipa::path(
    post, path = "/api/v1/providers/{provider_id}/rollback",
    tag = "providers",
    summary = "Reactivate a retained provider release",
    description = "Checks the retained binary and its compatibility with existing connections before \
        switching. A successful rollback sets the update policy to manual.",
    params(ProviderPath),
    request_body = RollbackProviderRequest,
    responses(
        (status = 200, description = "The newly active provider.", body = ProviderResponse),
        (status = 400, description = "The artifact or recovery reason is invalid.", body = ErrorResponse),
        (status = 404, description = "The provider or installation was not found.", body = ErrorResponse),
        (
            status = 409,
            description = "The provider is pinned, the deployment changed or the candidate cannot be activated.",
            body = ErrorResponse
        )
    )
)]
pub(super) async fn rollback_provider(
    State(state): State<HttpState>,
    Path(path): Path<ProviderPath>,
    body: Result<Json<RollbackProviderRequest>, JsonRejection>,
) -> Result<Json<ProviderResponse>, HttpError> {
    let Json(body) =
        body.map_err(|_| HttpError::invalid_request("provider rollback request is invalid"))?;
    let provider = state
        .application
        .providers
        .rollback_provider(RollbackProvider {
            provider_id: path.provider_id,
            retained_artifact_id: body.retained_artifact_id,
            new_artifact_id: crate::random_uuid()?,
            expected_generation: body.expected_generation.0,
            recovery_reason: body.recovery_reason,
            selected_at: OffsetDateTime::now_utc(),
        })
        .await?;
    Ok(Json(ProviderResponse::from_snapshot(provider)?))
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
            body = [ProviderSourceResponse]
        ),
        (status = 500, description = "Trakkin could not complete the registry operation.", body = ErrorResponse)
    )
)]
pub(super) async fn list_provider_sources(
    State(state): State<HttpState>,
) -> Result<Json<Vec<ProviderSourceResponse>>, HttpError> {
    Ok(Json(
        state
            .application
            .providers
            .list_provider_sources()
            .await?
            .into_iter()
            .map(ProviderSourceResponse::from_snapshot)
            .collect::<Result<_, _>>()?,
    ))
}

#[utoipa::path(
    post, path = "/api/v1/provider-sources",
    tag = "providers",
    summary = "Register a provider repository",
    description = "Set `trustExecution` only if Trakkin may run binaries from this repository. A \
        publisher, when supplied, sets a separate signature requirement.",
    request_body = TrustProviderSourceRequest,
    responses(
        (
            status = 201,
            description = "The registered source. Check `lastError` if the release list is empty.",
            body = ProviderSourceResponse
        ),
        (status = 400, description = "The repository URL or publisher is invalid.", body = ErrorResponse),
        (status = 409, description = "This repository is already registered.", body = ErrorResponse),
        (status = 500, description = "Trakkin could not complete the registry operation.", body = ErrorResponse)
    )
)]
pub(super) async fn trust_provider_source(
    State(state): State<HttpState>,
    payload: Result<Json<TrustProviderSourceRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<ProviderSourceResponse>), HttpError> {
    let Json(payload) =
        payload.map_err(|_| HttpError::invalid_request("request body is invalid"))?;
    let source = state
        .application
        .providers
        .trust_provider_source(TrustProviderSource {
            source_id: crate::random_uuid()?,
            checks: payload.checks.map(Into::into).unwrap_or_default(),
            trust_execution: payload.trust_execution,
            publisher: payload.publisher.map(Into::into),
            repository_url: payload.repository_url,
            trusted_at: OffsetDateTime::now_utc(),
        })
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(ProviderSourceResponse::from_snapshot(source)?),
    ))
}

#[utoipa::path(
    put, path = "/api/v1/provider-sources/{source_id}/trust",
    tag = "providers",
    summary = "Change execution trust for a repository",
    description = "Revoking trust blocks execution without uninstalling providers or deleting their \
        connections.",
    params(SourcePath),
    request_body = ChangeProviderSourceTrustRequest,
    responses(
        (status = 200, description = "The updated trust state.", body = ProviderSourceResponse),
        (status = 400, description = "The source ID or trust setting is invalid.", body = ErrorResponse),
        (status = 404, description = "No provider repository has this ID.", body = ErrorResponse),
        (status = 500, description = "Trakkin could not complete the registry operation.", body = ErrorResponse)
    )
)]
pub(super) async fn change_provider_source_trust(
    State(state): State<HttpState>,
    Path(path): Path<SourcePath>,
    body: Result<Json<ChangeProviderSourceTrustRequest>, JsonRejection>,
) -> Result<Json<ProviderSourceResponse>, HttpError> {
    let Json(body) =
        body.map_err(|_| HttpError::invalid_request("provider trust request is invalid"))?;
    let source = state
        .application
        .providers
        .change_provider_source_trust(ChangeProviderSourceTrust {
            source_id: parse_source_id(&path.source_id)?,
            trusted: body.trusted,
            changed_at: OffsetDateTime::now_utc(),
        })
        .await?;
    Ok(Json(ProviderSourceResponse::from_snapshot(source)?))
}

#[utoipa::path(
    put, path = "/api/v1/provider-sources/{source_id}/checks",
    tag = "providers",
    summary = "Configure automatic checks for a provider source",
    description = "Save a source's check interval independently of execution trust and provider installation policies.",
    params(SourcePath),
    request_body = ProviderSourceChecks,
    responses(
        (status = 200, description = "The source with its saved schedule.", body = ProviderSourceResponse),
        (status = 400, description = "The source ID or check interval is invalid.", body = ErrorResponse),
        (status = 404, description = "No provider repository has this ID.", body = ErrorResponse),
        (status = 500, description = "Trakkin could not save the schedule.", body = ErrorResponse)
    )
)]
pub(super) async fn change_provider_source_checks(
    State(state): State<HttpState>,
    Path(path): Path<SourcePath>,
    body: Result<Json<ProviderSourceChecks>, JsonRejection>,
) -> Result<Json<ProviderSourceResponse>, HttpError> {
    let Json(checks) =
        body.map_err(|_| HttpError::invalid_request("provider source checks are invalid"))?;
    let source = state
        .application
        .providers
        .change_provider_source_checks(ChangeProviderSourceChecks {
            source_id: parse_source_id(&path.source_id)?,
            checks: checks.into(),
        })
        .await?;
    Ok(Json(ProviderSourceResponse::from_snapshot(source)?))
}

#[utoipa::path(
    post, path = "/api/v1/provider-sources/{source_id}/refresh",
    tag = "providers",
    summary = "Check a registry for releases",
    description = "Refreshes the release list and checks installed providers for updates. Providers set \
        to automatic updates may switch to a verified newer release.",
    params(SourcePath),
    responses(
        (status = 200, description = "The source after the registry check.", body = ProviderSourceResponse),
        (status = 400, description = "Expected a registry UUID.", body = ErrorResponse),
        (status = 404, description = "No provider repository has this ID.", body = ErrorResponse),
        (status = 409, description = "The source cannot be refreshed in its current state.", body = ErrorResponse),
        (
            status = 502,
            description = "The registry check failed or returned invalid release data.",
            body = ErrorResponse
        )
    )
)]
pub(super) async fn refresh_provider_source(
    State(state): State<HttpState>,
    Path(path): Path<SourcePath>,
) -> Result<Json<ProviderSourceResponse>, HttpError> {
    let source_id = parse_source_id(&path.source_id)?;
    let source = state
        .application
        .providers
        .refresh_provider_source(RefreshProviderSource {
            source_id,
            checked_at: OffsetDateTime::now_utc(),
        })
        .await?;
    Ok(Json(ProviderSourceResponse::from_snapshot(source)?))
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
        (status = 400, description = "Expected a registry UUID.", body = ErrorResponse),
        (status = 404, description = "No provider repository has this ID.", body = ErrorResponse),
        (status = 409, description = "Installed providers still depend on this source.", body = ErrorResponse),
        (status = 500, description = "Trakkin could not complete the registry operation.", body = ErrorResponse)
    )
)]
pub(super) async fn remove_provider_source(
    State(state): State<HttpState>,
    Path(path): Path<SourcePath>,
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
        `compatibility` and `verificationError` before passing `indexDigest` to install or update.",
    params(ReleasePath),
    responses(
        (
            status = 200,
            description = "Release metadata and the digest of the inspected index.",
            body = ProviderReleaseInspectionResponse
        ),
        (status = 400, description = "The source, provider ID or version is invalid.", body = ErrorResponse),
        (status = 404, description = "The requested source or release was not found.", body = ErrorResponse),
        (status = 502, description = "The registry returned invalid release data.", body = ErrorResponse),
        (status = 503, description = "The provider is unavailable.", body = ErrorResponse)
    )
)]
pub(super) async fn inspect_provider_release(
    State(state): State<HttpState>,
    Path(path): Path<ReleasePath>,
) -> Result<Json<ProviderReleaseInspectionResponse>, HttpError> {
    let inspection = state
        .application
        .providers
        .inspect_provider_release(InspectProviderRelease {
            source_id: parse_source_id(&path.source_id)?,
            provider_id: path.provider_id,
            version: path.version,
        })
        .await?;
    Ok(Json(ProviderReleaseInspectionResponse::from_snapshot(
        inspection,
    )?))
}

#[utoipa::path(
    get, path = "/api/v1/providers",
    tag = "providers",
    summary = "List installed providers",
    description = "Shows the active release of each provider. To see releases that are available but \
        not installed, list provider registries instead.",
    responses(
        (status = 200, description = "Installed providers and any known updates.", body = [ProviderResponse]),
        (status = 500, description = "Trakkin could not complete the registry operation.", body = ErrorResponse)
    )
)]
pub(super) async fn list_providers(
    State(state): State<HttpState>,
) -> Result<Json<Vec<ProviderResponse>>, HttpError> {
    Ok(Json(
        state
            .application
            .providers
            .list_providers()
            .await?
            .into_iter()
            .map(ProviderResponse::from_snapshot)
            .collect::<Result<_, _>>()?,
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
        (status = 201, description = "The installed provider.", body = ProviderResponse),
        (status = 400, description = "The release selection is invalid.", body = ErrorResponse),
        (status = 404, description = "The source or release was not found for this platform.", body = ErrorResponse),
        (
            status = 409,
            description = "The provider is already installed or the source cannot be used.",
            body = ErrorResponse
        ),
        (status = 500, description = "Trakkin could not complete the registry operation.", body = ErrorResponse),
        (
            status = 502,
            description = "The provider artifact failed validation or could not start.",
            body = ErrorResponse
        )
    )
)]
pub(super) async fn install_provider(
    State(state): State<HttpState>,
    payload: Result<Json<InstallProviderRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<ProviderResponse>), HttpError> {
    let Json(payload) =
        payload.map_err(|_| HttpError::invalid_request("request body is invalid"))?;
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
        Json(ProviderResponse::from_snapshot(provider)?),
    ))
}

#[utoipa::path(
    post, path = "/api/v1/providers/{provider_id}/update",
    tag = "providers",
    summary = "Replace the active provider release",
    description = "Inspect the target release first. The digest identifies the exact index to install, \
        even if the version tag moves. Unpin the provider before updating it.",
    params(ProviderPath),
    request_body = UpdateProviderRequest,
    responses(
        (status = 200, description = "The provider after activation.", body = ProviderResponse),
        (status = 400, description = "The release is invalid or older than the installed version.", body = ErrorResponse),
        (status = 404, description = "The provider is not installed.", body = ErrorResponse),
        (status = 409, description = "The provider is pinned, the digest is already active or the deployment changed.", body = ErrorResponse),
        (status = 500, description = "Trakkin could not complete the registry operation.", body = ErrorResponse),
        (
            status = 502,
            description = "Trakkin could not verify or start the candidate release.",
            body = ErrorResponse
        )
    )
)]
pub(super) async fn update_provider(
    State(state): State<HttpState>,
    Path(path): Path<ProviderPath>,
    payload: Result<Json<UpdateProviderRequest>, JsonRejection>,
) -> Result<Json<ProviderResponse>, HttpError> {
    let Json(payload) =
        payload.map_err(|_| HttpError::invalid_request("request body is invalid"))?;
    let provider = state
        .application
        .providers
        .update_provider(UpdateProvider {
            provider_id: path.provider_id,
            artifact_id: crate::random_uuid()?,
            version: payload.version,
            index_digest: payload.index_digest,
            updated_at: OffsetDateTime::now_utc(),
        })
        .await?;
    Ok(Json(ProviderResponse::from_snapshot(provider)?))
}

#[utoipa::path(
    put, path = "/api/v1/providers/{provider_id}/update-policy",
    tag = "providers",
    summary = "Change how a provider receives updates",
    description = "Enabling automatic updates can trigger an update immediately. If the update fails, \
        the new policy may already be in effect.",
    params(ProviderPath),
    request_body = ChangeProviderUpdatePolicyRequest,
    responses(
        (status = 200, description = "The provider with the saved update policy.", body = ProviderResponse),
        (status = 400, description = "The selected policy is invalid.", body = ErrorResponse),
        (status = 404, description = "The provider is not installed.", body = ErrorResponse),
        (status = 500, description = "Trakkin could not complete the registry operation.", body = ErrorResponse),
        (status = 502, description = "A pending update failed after the policy was saved.", body = ErrorResponse)
    )
)]
pub(super) async fn change_provider_update_policy(
    State(state): State<HttpState>,
    Path(path): Path<ProviderPath>,
    payload: Result<Json<ChangeProviderUpdatePolicyRequest>, JsonRejection>,
) -> Result<Json<ProviderResponse>, HttpError> {
    let Json(payload) =
        payload.map_err(|_| HttpError::invalid_request("request body is invalid"))?;
    let provider = state
        .application
        .providers
        .change_provider_update_policy(ChangeProviderUpdatePolicy {
            provider_id: path.provider_id,
            update_policy: payload.update_policy.into(),
            updated_at: OffsetDateTime::now_utc(),
        })
        .await?;
    Ok(Json(ProviderResponse::from_snapshot(provider)?))
}

#[utoipa::path(
    delete, path = "/api/v1/providers/{provider_id}",
    tag = "providers",
    summary = "Uninstall a provider",
    description = "Remove dependent connections first. The provider repository stays registered.",
    params(ProviderPath),
    responses(
        (status = 204, description = "The provider is uninstalled."),
        (status = 404, description = "The provider is not installed.", body = ErrorResponse),
        (status = 409, description = "A connection still uses this provider.", body = ErrorResponse),
        (status = 500, description = "Trakkin could not complete the registry operation.", body = ErrorResponse)
    )
)]
pub(super) async fn remove_provider(
    State(state): State<HttpState>,
    Path(path): Path<ProviderPath>,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ApplicationErrorCode;

    #[test]
    fn malformed_source_id_uses_structured_field_error() {
        let error = parse_source_id("not-a-uuid")
            .expect_err("malformed source ID is rejected")
            .0;

        assert_eq!(error.code, ApplicationErrorCode::InvalidField);
        assert_eq!(error.field_problems[0].path, "sourceId");
        assert_eq!(error.field_problems[0].code, "invalid_uuid");
    }
}
