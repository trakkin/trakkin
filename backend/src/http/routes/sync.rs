use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, patch, post, put},
};
use uuid::Uuid;

use crate::{
    Application,
    error::Error,
    http::{
        dto::sync::{PolicyRequest, PolicyResponse, ReviewRequest, RunResponse, WriteResponse},
        error::ErrorResponse,
    },
    models::sync::Unmatched,
};

pub(super) fn router() -> Router<Arc<Application>> {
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
pub(in crate::http) async fn list_policies(
    State(application): State<Arc<Application>>,
) -> Result<Json<Vec<PolicyResponse>>, Error> {
    let policies = application.sync.policies.list().await?;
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
        (status = 422, description = "A setting is not valid.", body = ErrorResponse)
    )
)]
pub(in crate::http) async fn create_policy(
    State(application): State<Arc<Application>>,
    Json(request): Json<PolicyRequest>,
) -> Result<(StatusCode, Json<PolicyResponse>), Error> {
    let policy = application.sync.create_policy(request.into()).await?;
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
        (status = 422, description = "A setting is not valid.", body = ErrorResponse)
    )
)]
pub(in crate::http) async fn update_policy(
    State(application): State<Arc<Application>>,
    Path(id): Path<Uuid>,
    Json(request): Json<PolicyRequest>,
) -> Result<Json<PolicyResponse>, Error> {
    let policy = application.sync.update_policy(id, request.into()).await?;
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
pub(in crate::http) async fn delete_policy(
    State(application): State<Arc<Application>>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, Error> {
    application.sync.policies.delete(id).await?;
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
pub(in crate::http) async fn list_runs(
    State(application): State<Arc<Application>>,
) -> Result<Json<Vec<RunResponse>>, Error> {
    let runs = application.sync.store.recent().await?;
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
pub(in crate::http) async fn start_run(
    State(application): State<Arc<Application>>,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<RunResponse>), Error> {
    let run = application.sync.start(id).await?;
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
pub(in crate::http) async fn get_run(
    State(application): State<Arc<Application>>,
    Path(id): Path<Uuid>,
) -> Result<Json<RunResponse>, Error> {
    Ok(Json(application.sync.store.run(id).await?.into()))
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
pub(in crate::http) async fn list_writes(
    State(application): State<Arc<Application>>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<WriteResponse>>, Error> {
    let writes = application.sync.store.writes(id).await?;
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
pub(in crate::http) async fn review_write(
    State(application): State<Arc<Application>>,
    Path((id, write_id)): Path<(Uuid, Uuid)>,
    Json(request): Json<ReviewRequest>,
) -> Result<Json<WriteResponse>, Error> {
    let store = &application.sync.store;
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
pub(in crate::http) async fn list_unmatched(
    State(application): State<Arc<Application>>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<Unmatched>>, Error> {
    Ok(Json(application.sync.store.unmatched(id).await?))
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
pub(in crate::http) async fn apply_run(
    State(application): State<Arc<Application>>,
    Path(id): Path<Uuid>,
) -> Result<Json<RunResponse>, Error> {
    Ok(Json(application.sync.apply(id).await?.into()))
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
pub(in crate::http) async fn cancel_run(
    State(application): State<Arc<Application>>,
    Path(id): Path<Uuid>,
) -> Result<Json<RunResponse>, Error> {
    Ok(Json(application.sync.store.cancel(id).await?.into()))
}
