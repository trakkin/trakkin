use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, patch, post, put},
};
use uuid::Uuid;

use crate::{
    http::{
        dto::sync::{PolicyRequest, PolicyResponse, ReviewRequest, RunResponse, WriteResponse},
        error::{ApiPath, ErrorResponse, HttpError, JsonBody},
        state::HttpState,
    },
    models::sync::Unmatched,
};

pub(super) fn router() -> Router<HttpState> {
    Router::new()
        .route(
            "/api/v1/sync/policies",
            get(list_policies).post(create_policy),
        )
        .route(
            "/api/v1/sync/policies/{id}",
            put(update_policy).delete(delete_policy),
        )
        .route("/api/v1/sync/policies/{id}/runs", post(start_run))
        .route("/api/v1/sync/runs", get(list_runs))
        .route("/api/v1/sync/runs/{id}", get(get_run))
        .route("/api/v1/sync/runs/{id}/writes", get(list_writes))
        .route(
            "/api/v1/sync/runs/{id}/writes/{write_id}",
            patch(review_write),
        )
        .route("/api/v1/sync/runs/{id}/unmatched", get(list_unmatched))
        .route("/api/v1/sync/runs/{id}/apply", post(apply_run))
        .route("/api/v1/sync/runs/{id}/cancel", post(cancel_run))
}

#[utoipa::path(
    get, path = "/api/v1/sync/policies",
    tag = "synchronization",
    summary = "List policies",
    responses(
        (status = 200, description = "Policies, oldest first.", body = [PolicyResponse])
    )
)]
pub(super) async fn list_policies(
    State(state): State<HttpState>,
) -> Result<Json<Vec<PolicyResponse>>, HttpError> {
    let policies = state.application.sync.policies.list().await?;
    Ok(Json(policies.into_iter().map(Into::into).collect()))
}

#[utoipa::path(
    post, path = "/api/v1/sync/policies",
    tag = "synchronization",
    summary = "Create a policy",
    request_body = PolicyRequest,
    responses(
        (status = 201, description = "The policy.", body = PolicyResponse),
        (status = 404, description = "One of the libraries does not exist.", body = ErrorResponse),
        (status = 400, description = "A setting is not valid.", body = ErrorResponse)
    )
)]
pub(super) async fn create_policy(
    State(state): State<HttpState>,
    JsonBody(request): JsonBody<PolicyRequest>,
) -> Result<(StatusCode, Json<PolicyResponse>), HttpError> {
    let policy = state.application.sync.create_policy(request.into()).await?;
    Ok((StatusCode::CREATED, Json(policy.into())))
}

#[utoipa::path(
    put, path = "/api/v1/sync/policies/{id}",
    tag = "synchronization",
    summary = "Change a policy",
    params(("id" = Uuid, Path, description = "ID of the policy.")),
    request_body = PolicyRequest,
    responses(
        (status = 200, description = "The policy. A run that has started keeps its libraries.", body = PolicyResponse),
        (status = 404, description = "The policy or one of the libraries does not exist.", body = ErrorResponse),
        (status = 400, description = "A setting is not valid.", body = ErrorResponse)
    )
)]
pub(super) async fn update_policy(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
    JsonBody(request): JsonBody<PolicyRequest>,
) -> Result<Json<PolicyResponse>, HttpError> {
    let policy = state
        .application
        .sync
        .update_policy(id, request.into())
        .await?;
    Ok(Json(policy.into()))
}

#[utoipa::path(
    delete, path = "/api/v1/sync/policies/{id}",
    tag = "synchronization",
    summary = "Delete a policy",
    params(("id" = Uuid, Path, description = "ID of the policy.")),
    responses(
        (status = 204, description = "The policy and its runs are gone. Written changes stay."),
        (status = 404, description = "The policy does not exist.", body = ErrorResponse)
    )
)]
pub(super) async fn delete_policy(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<StatusCode, HttpError> {
    state.application.sync.policies.delete(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get, path = "/api/v1/sync/runs",
    tag = "synchronization",
    summary = "List recent runs",
    responses(
        (status = 200, description = "The latest 50 runs, newest first.", body = [RunResponse])
    )
)]
pub(super) async fn list_runs(
    State(state): State<HttpState>,
) -> Result<Json<Vec<RunResponse>>, HttpError> {
    let runs = state.application.sync.store.recent().await?;
    Ok(Json(runs.into_iter().map(Into::into).collect()))
}

#[utoipa::path(
    post, path = "/api/v1/sync/policies/{id}/runs",
    tag = "synchronization",
    summary = "Run a policy",
    params(("id" = Uuid, Path, description = "ID of the policy.")),
    responses(
        (status = 202, description = "The queued run.", body = RunResponse),
        (status = 404, description = "The policy does not exist.", body = ErrorResponse),
        (status = 409, description = "The policy has a run that is not finished.", body = ErrorResponse)
    )
)]
pub(super) async fn start_run(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<(StatusCode, Json<RunResponse>), HttpError> {
    let run = state.application.sync.start(id).await?;
    Ok((StatusCode::ACCEPTED, Json(run.into())))
}

#[utoipa::path(
    get, path = "/api/v1/sync/runs/{id}",
    tag = "synchronization",
    summary = "Read a run",
    params(("id" = Uuid, Path, description = "ID of the run.")),
    responses(
        (status = 200, description = "The run.", body = RunResponse),
        (status = 404, description = "The run does not exist.", body = ErrorResponse)
    )
)]
pub(super) async fn get_run(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Json<RunResponse>, HttpError> {
    Ok(Json(state.application.sync.store.run(id).await?.into()))
}

#[utoipa::path(
    get, path = "/api/v1/sync/runs/{id}/writes",
    tag = "synchronization",
    summary = "List the writes of a run",
    params(("id" = Uuid, Path, description = "ID of the run.")),
    responses(
        (status = 200, description = "Writes in the order they are sent.", body = [WriteResponse]),
        (status = 404, description = "The run does not exist.", body = ErrorResponse)
    )
)]
pub(super) async fn list_writes(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Json<Vec<WriteResponse>>, HttpError> {
    let writes = state.application.sync.store.writes(id).await?;
    Ok(Json(writes.into_iter().map(Into::into).collect()))
}

#[utoipa::path(
    patch, path = "/api/v1/sync/runs/{id}/writes/{write_id}",
    tag = "synchronization",
    summary = "Keep or leave out a change",
    params(
        ("id" = Uuid, Path, description = "ID of the run."),
        ("write_id" = Uuid, Path, description = "ID of the write.")
    ),
    request_body = ReviewRequest,
    responses(
        (status = 200, description = "The write.", body = WriteResponse),
        (status = 404, description = "The run or write does not exist.", body = ErrorResponse),
        (status = 409, description = "The run is not waiting for a review.", body = ErrorResponse)
    )
)]
pub(super) async fn review_write(
    State(state): State<HttpState>,
    ApiPath((id, write_id)): ApiPath<(Uuid, Uuid)>,
    JsonBody(request): JsonBody<ReviewRequest>,
) -> Result<Json<WriteResponse>, HttpError> {
    let store = &state.application.sync.store;
    Ok(Json(
        store.include(id, write_id, request.include).await?.into(),
    ))
}

#[utoipa::path(
    get, path = "/api/v1/sync/runs/{id}/unmatched",
    tag = "synchronization",
    summary = "List what a run could not match",
    params(("id" = Uuid, Path, description = "ID of the run.")),
    responses(
        (status = 200, description = "Titles that have nothing to update in the destination.", body = [Unmatched]),
        (status = 404, description = "The run does not exist.", body = ErrorResponse)
    )
)]
pub(super) async fn list_unmatched(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Json<Vec<Unmatched>>, HttpError> {
    Ok(Json(state.application.sync.store.unmatched(id).await?))
}

#[utoipa::path(
    post, path = "/api/v1/sync/runs/{id}/apply",
    tag = "synchronization",
    summary = "Write the changes of a reviewed run",
    params(("id" = Uuid, Path, description = "ID of the run.")),
    responses(
        (status = 200, description = "The run, which now writes in the background.", body = RunResponse),
        (status = 404, description = "The run does not exist.", body = ErrorResponse),
        (status = 409, description = "The run is not waiting for a review.", body = ErrorResponse)
    )
)]
pub(super) async fn apply_run(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Json<RunResponse>, HttpError> {
    Ok(Json(state.application.sync.store.apply(id).await?.into()))
}

#[utoipa::path(
    post, path = "/api/v1/sync/runs/{id}/cancel",
    tag = "synchronization",
    summary = "Cancel a run",
    params(("id" = Uuid, Path, description = "ID of the run.")),
    responses(
        (status = 200, description = "The run. Changes that were already written stay.", body = RunResponse),
        (status = 404, description = "The run does not exist.", body = ErrorResponse)
    )
)]
pub(super) async fn cancel_run(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Json<RunResponse>, HttpError> {
    Ok(Json(state.application.sync.store.cancel(id).await?.into()))
}
