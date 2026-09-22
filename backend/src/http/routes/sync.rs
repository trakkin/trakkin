use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post, put},
};
use serde::Deserialize;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{
    error::ApplicationError,
    http::{
        dto::sync::{PolicyRequest, PolicyResponse, RunDetail, WritesPage},
        error::{ApiPath, ApiQuery, ErrorResponse, HttpError, JsonBody},
        state::HttpState,
    },
    models::sync::{ReviewDecision, Unmatched},
    storage::sync::{RunStatus, RunsPage},
};

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "A single decision applied to the selected writes in one run.",
    examples(
        json!({
            "reviewToken": "7c848bc9-32a5-4443-b458-ad8c4c6ed930",
            "writes": ["3b9384a5-65f5-4486-adde-dac0bc95177a"],
            "decision": {"action": "approve"}
        })
    )
)]
pub(super) struct Review {
    #[doc = "Select between 1 and 1,000 pending write IDs. Omit to approve all pending changes."]
    #[schema(min_items = 1, max_items = 1000)]
    writes: Option<Vec<Uuid>>,
    #[doc = "The reviewToken of the run containing the proposals you reviewed."]
    review_token: Uuid,
    decision: ReviewDecision,
}

#[derive(Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub(super) struct RunsQuery {
    #[doc = "Limit results to runs of this policy."]
    policy_id: Option<Uuid>,
    #[doc = "Only return runs currently in this state."]
    status: Option<RunStatus>,
    #[doc = "Use `nextCursor` from the previous page to read older runs."]
    cursor: Option<Uuid>,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(super) struct PageQuery {
    #[doc = "Write ID from `nextWriteCursor` on the run or `nextCursor` on the previous page."]
    cursor: Option<Uuid>,
}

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
        .route("/api/v1/sync/policies/{id}/runs", post(start))
        .route("/api/v1/sync/runs", get(runs))
        .route("/api/v1/sync/runs/{id}", get(run))
        .route("/api/v1/sync/runs/{id}/writes", get(run_writes))
        .route("/api/v1/sync/runs/{id}/unmatched", get(list_unmatched))
        .route("/api/v1/sync/runs/{id}/review", post(review))
        .route("/api/v1/sync/runs/{id}/cancel", post(cancel))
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
        (status = 204, description = "The policy is gone. Its runs and written changes stay."),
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
    post, path = "/api/v1/sync/policies/{id}/runs",
    tag = "synchronization",
    summary = "Start a policy run",
    description = "Queues planning, which may look up missing items through providers.",
    params(("id" = Uuid, Path, description = "Policy ID.")),
    responses(
        (
            status = 200,
            description = "The queued run. Poll its ID for the plan and delivery results.",
            body = RunDetail
        ),
        (status = 404, description = "The policy does not exist.", body = ErrorResponse),
        (status = 409, description = "The policy already has an active run.", body = ErrorResponse)
    )
)]
pub(super) async fn start(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Json<RunDetail>, HttpError> {
    Ok(Json(state.application.sync.start(id).await?.into()))
}

#[utoipa::path(
    get, path = "/api/v1/sync/runs",
    tag = "synchronization",
    summary = "List synchronization runs",
    description = "Runs appear newest first. Keep the same filters when following a cursor.",
    params(RunsQuery),
    responses(
        (status = 200, description = "Up to 25 runs.", body = RunsPage),
        (status = 400, description = "The policy ID, status filter or cursor is invalid.", body = ErrorResponse)
    )
)]
pub(super) async fn runs(
    State(state): State<HttpState>,
    ApiQuery(query): ApiQuery<RunsQuery>,
) -> Result<Json<RunsPage>, HttpError> {
    Ok(Json(
        state
            .application
            .sync
            .store
            .runs(query.policy_id, query.status, query.cursor)
            .await
            .map_err(ApplicationError::from)?,
    ))
}

#[utoipa::path(
    get, path = "/api/v1/sync/runs/{id}",
    tag = "synchronization",
    summary = "Get a synchronization run",
    description = "Review counts cover the whole run. Only the first page of writes is included. Pass \
        `nextWriteCursor` to the writes endpoint for the rest.",
    params(("id" = Uuid, Path, description = "Synchronization run ID.")),
    responses(
        (status = 200, description = "Run status and up to 25 writes.", body = RunDetail),
        (status = 400, description = "The run ID is invalid.", body = ErrorResponse),
        (status = 409, description = "The run is no longer available.", body = ErrorResponse)
    )
)]
pub(super) async fn run(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Json<RunDetail>, HttpError> {
    Ok(Json(
        state
            .application
            .sync
            .store
            .run(id)
            .await
            .map_err(ApplicationError::from)?
            .into(),
    ))
}

#[utoipa::path(
    get, path = "/api/v1/sync/runs/{id}/writes",
    tag = "synchronization",
    summary = "Page through a run's writes",
    description = "Start with `nextWriteCursor` from the run detail, then use `nextCursor` from each \
        page.",
    params(
        ("id" = Uuid, Path, description = "Synchronization run ID."),
        PageQuery
    ),
    responses(
        (status = 200, description = "Up to 25 proposed writes and their delivery outcomes.", body = WritesPage),
        (status = 400, description = "The run ID or write cursor is invalid.", body = ErrorResponse)
    )
)]
pub(super) async fn run_writes(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
    ApiQuery(query): ApiQuery<PageQuery>,
) -> Result<Json<WritesPage>, HttpError> {
    Ok(Json(
        state
            .application
            .sync
            .store
            .run_writes(id, query.cursor)
            .await
            .map_err(ApplicationError::from)?
            .into(),
    ))
}

#[utoipa::path(
    get, path = "/api/v1/sync/runs/{id}/unmatched",
    tag = "synchronization",
    summary = "List what a run could not match",
    params(("id" = Uuid, Path, description = "Synchronization run ID.")),
    responses(
        (status = 200, description = "Titles that have nothing to update in a destination.", body = [Unmatched]),
        (status = 400, description = "The run ID is invalid.", body = ErrorResponse)
    )
)]
pub(super) async fn list_unmatched(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Json<Vec<Unmatched>>, HttpError> {
    Ok(Json(
        state
            .application
            .sync
            .store
            .unmatched(id)
            .await
            .map_err(ApplicationError::from)?,
    ))
}

#[utoipa::path(
    post, path = "/api/v1/sync/runs/{id}/review",
    tag = "synchronization",
    summary = "Review selected writes",
    description = "Review up to 1,000 writes together.",
    params(("id" = Uuid, Path, description = "Synchronization run ID.")),
    request_body = Review,
    responses(
        (status = 200, description = "The updated run. Approved writes are queued for delivery.", body = RunDetail),
        (
            status = 400,
            description = "The selection is invalid.",
            body = ErrorResponse
        ),
        (status = 409, description = "The run is no longer open for review.", body = ErrorResponse)
    )
)]
pub(super) async fn review(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
    JsonBody(review): JsonBody<Review>,
) -> Result<Json<RunDetail>, HttpError> {
    Ok(Json(
        state
            .application
            .sync
            .store
            .review(
                id,
                review.review_token,
                review.writes.as_deref(),
                review.decision,
            )
            .await
            .map_err(ApplicationError::from)?
            .into(),
    ))
}

#[utoipa::path(
    post, path = "/api/v1/sync/runs/{id}/cancel",
    tag = "synchronization",
    summary = "Cancel a run",
    description = "Stops planning and cancels unsent writes. A request already sent to a provider may \
        still take effect.",
    params(("id" = Uuid, Path, description = "Synchronization run ID.")),
    responses(
        (status = 204, description = "The run was cancelled."),
        (status = 400, description = "The run ID is invalid.", body = ErrorResponse),
        (status = 409, description = "The run cannot be cancelled in its current state.", body = ErrorResponse)
    )
)]
pub(super) async fn cancel(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<StatusCode, HttpError> {
    state
        .application
        .sync
        .store
        .cancel(id)
        .await
        .map_err(ApplicationError::from)?;
    Ok(StatusCode::NO_CONTENT)
}
