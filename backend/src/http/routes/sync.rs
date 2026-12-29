use axum::{
    Extension, Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use serde::Deserialize;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    http::{
        dto::sync::{
            AttemptAction, Policy, PolicyDraft, Preview, PreviewRequest, RunDetail, WritesPage,
        },
        error::{ApiPath, ApiQuery, ErrorResponse, HttpError, JsonBody},
        state::HttpState,
    },
    models::{
        auth::User,
        sync::{RecoveryRequest, ReviewDecision},
    },
    storage::sync::{FindingItemsPage, FindingsPage, RunStatus, RunsPage},
};

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "A replacement draft and the revision it was based on. A stale revision returns HTTP 409."
)]
pub(super) struct UpdatePolicy {
    #[schema(minimum = 1)]
    revision: i64,
    policy: PolicyDraft,
}

#[derive(Deserialize, ToSchema)]
#[schema(
    description = "Controls whether the saved run can proceed to delivery without review.",
    examples(json!({"preview": true}))
)]
pub(super) struct Start {
    #[doc = "Set to true to stop after planning. False follows the policy's review rules."]
    preview: bool,
}

#[derive(Deserialize, ToSchema)]
#[schema(
    description = "A decision about a particular delivery attempt. A later attempt cannot be resolved using an earlier attempt number.",
    examples(
        json!({
            "write": "3b9384a5-65f5-4486-adde-dac0bc95177a",
            "attempt": 1,
            "action": "check_again"
        })
    )
)]
pub(super) struct ResolveAttempt {
    #[doc = "The ID of the uncertain write."]
    write: Uuid,
    #[doc = "The `attempts` count on the write you reviewed."]
    #[schema(minimum = 1)]
    attempt: i32,
    action: AttemptAction,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "A single decision applied to the selected writes in one run.",
    examples(
        json!({
            "reviewToken": "7c848bc9-32a5-4443-b458-ad8c4c6ed930",
            "writes": ["3b9384a5-65f5-4486-adde-dac0bc95177a"],
            "decision": {"action": "approve"}
        }),
        json!({
            "reviewToken": "7c848bc9-32a5-4443-b458-ad8c4c6ed930",
            "writes": ["3b9384a5-65f5-4486-adde-dac0bc95177a"],
            "decision": {"action": "skip_and_lock", "mode": "until_sources_change"}
        })
    )
)]
pub(super) struct Review {
    #[doc = "Select between 1 and 1,000 pending write IDs. Omit to approve all pending changes only when none are entry removals."]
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
    destination: Option<Uuid>,
    parent: Option<String>,
    #[doc = "Write ID from `nextWriteCursor` on the run or `nextCursor` on the previous page."]
    cursor: Option<Uuid>,
}

#[derive(Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub(super) struct FindingsQuery {
    #[doc = "Show findings from this run instead of the latest results across policies."]
    run_id: Option<Uuid>,
    #[doc = "Group ID from the previous page's `nextCursor`."]
    cursor: Option<Uuid>,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(super) struct ItemPageQuery {
    #[doc = "Continue after the position returned as `nextCursor`."]
    cursor: Option<i32>,
}

pub(super) fn router() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/sync/preview", post(preview))
        .route("/api/v1/sync/policies", get(policies).post(create_policy))
        .route(
            "/api/v1/sync/policies/{id}",
            axum::routing::put(update_policy).delete(remove_policy),
        )
        .route("/api/v1/sync/policies/{id}/runs", post(start))
        .route("/api/v1/sync/runs", get(runs))
        .route("/api/v1/sync/runs/{id}", get(run))
        .route("/api/v1/sync/runs/{id}/writes", get(run_writes))
        .route("/api/v1/sync/findings", get(findings))
        .route("/api/v1/sync/findings/{id}/items", get(finding_items))
        .route("/api/v1/sync/recoveries", post(recover))
        .route("/api/v1/sync/runs/{id}/review", post(review))
        .route("/api/v1/sync/runs/{id}/resolve", post(resolve_attempt))
        .route("/api/v1/sync/runs/{id}/cancel", post(cancel))
}

#[utoipa::path(
    post, path = "/api/v1/sync/preview",
    tag = "synchronization",
    summary = "Preview synchronization without starting a run",
    description = "Uses the saved catalog, mappings and locks. It does not contact providers or save a \
        run for later approval. To review a saved plan, start a policy run with `preview` set to \
        `true`.",
    request_body = PreviewRequest,
    responses(
        (status = 200, description = "Proposed writes and a summary of findings.", body = Preview),
        (status = 400, description = "The route or field selections are invalid.", body = ErrorResponse),
        (status = 404, description = "A required library is unavailable.", body = ErrorResponse)
    )
)]
pub(super) async fn preview(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    JsonBody(request): JsonBody<PreviewRequest>,
) -> Result<Json<Preview>, HttpError> {
    Ok(Json(
        state
            .application
            .sync
            .preview_request(user.id, &request.into())
            .await?
            .into(),
    ))
}

#[utoipa::path(
    get, path = "/api/v1/sync/policies",
    tag = "synchronization",
    summary = "List synchronization policies",
    description = "Includes disabled policies. Use the returned revision when editing a policy.",
    responses(
        (status = 200, description = "Policies in this workspace.", body = [Policy]),
    )
)]
pub(super) async fn policies(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
) -> Result<Json<Vec<Policy>>, HttpError> {
    Ok(Json(
        state
            .application
            .sync
            .store
            .policies(user.id)
            .await
            .map_err(ApplicationError::from)?
            .into_iter()
            .map(Into::into)
            .collect(),
    ))
}

#[utoipa::path(
    post, path = "/api/v1/sync/policies",
    tag = "synchronization",
    summary = "Create a synchronization policy",
    description = "Checks the route against existing policies. Enabled policies cannot form cycles or \
        compete to write the same data to a destination.",
    request_body = PolicyDraft,
    responses(
        (status = 200, description = "The saved policy and its initial revision.", body = Policy),
        (status = 400, description = "The schedule, route or field selections are invalid.", body = ErrorResponse)
    )
)]
pub(super) async fn create_policy(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    JsonBody(policy): JsonBody<PolicyDraft>,
) -> Result<Json<Policy>, HttpError> {
    Ok(Json(
        state
            .application
            .sync
            .save_policy(user.id, None, policy.into())
            .await?
            .into(),
    ))
}

#[utoipa::path(
    put, path = "/api/v1/sync/policies/{id}",
    tag = "synchronization",
    summary = "Replace a synchronization policy",
    description = "Send the full draft with the revision you read. If someone else saved changes first, \
        reload the policy before submitting a new draft.",
    params(("id" = Uuid, Path, description = "Policy ID.")),
    request_body = UpdatePolicy,
    responses(
        (status = 200, description = "The saved policy with its new revision.", body = Policy),
        (status = 400, description = "The schedule, route or field selections are invalid.", body = ErrorResponse),
        (status = 409, description = "The policy changed or is no longer available.", body = ErrorResponse)
    )
)]
pub(super) async fn update_policy(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(id): ApiPath<Uuid>,
    JsonBody(update): JsonBody<UpdatePolicy>,
) -> Result<Json<Policy>, HttpError> {
    Ok(Json(
        state
            .application
            .sync
            .save_policy(user.id, Some((id, update.revision)), update.policy.into())
            .await?
            .into(),
    ))
}

#[utoipa::path(
    delete, path = "/api/v1/sync/policies/{id}",
    tag = "synchronization",
    summary = "Delete a synchronization policy",
    description = "Stops future runs of this policy. Existing run records remain in the workspace \
        history.",
    params(("id" = Uuid, Path, description = "Policy ID.")),
    responses(
        (status = 204, description = "The policy has been removed."),
        (status = 400, description = "The policy ID is invalid.", body = ErrorResponse)
    )
)]
pub(super) async fn remove_policy(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<StatusCode, HttpError> {
    state
        .application
        .sync
        .store
        .remove_policy(user.id, id)
        .await
        .map_err(ApplicationError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post, path = "/api/v1/sync/policies/{id}/runs",
    tag = "synchronization",
    summary = "Start a policy run",
    description = "Queues planning, which may look up missing items through providers. Set `preview` to \
        `true` to hold the writes for approval regardless of the policy's review setting.",
    params(("id" = Uuid, Path, description = "Policy ID.")),
    request_body = Start,
    responses(
        (
            status = 200,
            description = "The queued run. Poll its ID for the plan and delivery results.",
            body = RunDetail
        ),
        (status = 400, description = "Expected a policy UUID and a boolean `preview` value.", body = ErrorResponse),
        (status = 409, description = "The policy is unavailable or already has an active run.", body = ErrorResponse)
    )
)]
pub(super) async fn start(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(id): ApiPath<Uuid>,
    JsonBody(start): JsonBody<Start>,
) -> Result<Json<RunDetail>, HttpError> {
    Ok(Json(RunDetail::from_run(
        state
            .application
            .sync
            .start(user.id, id, start.preview)
            .await?,
        state.public_url(),
    )))
}

#[utoipa::path(
    get, path = "/api/v1/sync/runs",
    tag = "synchronization",
    summary = "List synchronization runs",
    description = "Runs appear newest first. Keep the same filters when following a cursor.",
    params(RunsQuery),
    responses(
        (status = 200, description = "Up to 25 runs in this workspace.", body = RunsPage),
        (status = 400, description = "The policy ID, status filter or cursor is invalid.", body = ErrorResponse)
    )
)]
pub(super) async fn runs(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiQuery(query): ApiQuery<RunsQuery>,
) -> Result<Json<RunsPage>, HttpError> {
    Ok(Json(
        state
            .application
            .sync
            .store
            .runs(user.id, query.policy_id, query.status, query.cursor)
            .await
            .map_err(ApplicationError::from)?,
    ))
}

#[utoipa::path(
    get, path = "/api/v1/sync/runs/{id}",
    tag = "synchronization",
    summary = "Get a synchronization run",
    description = "Review counts cover the whole run. Each group has its own pages of writes. Pass \
        `nextWriteCursor` to the writes endpoint for more ungrouped writes.",
    params(("id" = Uuid, Path, description = "Synchronization run ID.")),
    responses(
        (status = 200, description = "Run status, groups and up to 25 ungrouped writes.", body = RunDetail),
        (status = 400, description = "The run ID is invalid.", body = ErrorResponse),
        (status = 409, description = "The run is no longer available in this workspace.", body = ErrorResponse)
    )
)]
pub(super) async fn run(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Json<RunDetail>, HttpError> {
    Ok(Json(RunDetail::from_run(
        state
            .application
            .sync
            .store
            .run(user.id, id)
            .await
            .map_err(ApplicationError::from)?,
        state.public_url(),
    )))
}

#[utoipa::path(
    get, path = "/api/v1/sync/runs/{id}/writes",
    tag = "synchronization",
    summary = "Page through a run's writes",
    description = "Pass a group's `destination` and `parent` together or omit both for ungrouped writes. \
        Use `nextCursor` from each page to continue within the same selection.",
    params(
        ("id" = Uuid, Path, description = "Synchronization run ID."),
        PageQuery
    ),
    responses(
        (status = 200, description = "Up to 25 proposed writes and their delivery outcomes.", body = WritesPage),
        (status = 400, description = "The run ID, group or write cursor is invalid.", body = ErrorResponse)
    )
)]
pub(super) async fn run_writes(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(id): ApiPath<Uuid>,
    ApiQuery(query): ApiQuery<PageQuery>,
) -> Result<Json<WritesPage>, HttpError> {
    let group = match (query.destination, query.parent.as_deref()) {
        (Some(destination), Some(parent)) => Some((destination, parent)),
        (None, None) => None,
        _ => {
            return Err(ApplicationError::new(
                ApplicationErrorCode::InvalidRequest,
                "Provide both the destination and the parent.",
            )
            .into());
        }
    };
    Ok(Json(WritesPage::from_page(
        state
            .application
            .sync
            .store
            .run_writes(user.id, id, query.cursor, group)
            .await
            .map_err(ApplicationError::from)?,
        state.public_url(),
    )))
}

#[utoipa::path(
    get, path = "/api/v1/sync/findings",
    tag = "synchronization",
    summary = "List synchronization findings",
    description = "Without `runId`, this shows the latest run for each policy, excluding queued, \
        planning and cancelled runs. Specify a run to inspect an earlier result.",
    params(FindingsQuery),
    responses(
        (status = 200, description = "Up to 25 groups of related findings.", body = FindingsPage),
        (status = 400, description = "The run ID or cursor is invalid.", body = ErrorResponse)
    )
)]
pub(super) async fn findings(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiQuery(query): ApiQuery<FindingsQuery>,
) -> Result<Json<FindingsPage>, HttpError> {
    Ok(Json(
        state
            .application
            .sync
            .store
            .findings(user.id, query.run_id, query.cursor)
            .await
            .map_err(ApplicationError::from)?,
    ))
}

#[utoipa::path(
    get, path = "/api/v1/sync/findings/{id}/items",
    tag = "synchronization",
    summary = "List items behind a finding",
    description = "Use the group ID from the findings list. The cursor is a position within that group.",
    params(("id" = Uuid, Path, description = "Finding group ID."), ItemPageQuery),
    responses(
        (status = 200, description = "Up to 30 affected items in position order.", body = FindingItemsPage),
        (status = 400, description = "Expected a group UUID and an integer cursor.", body = ErrorResponse)
    )
)]
pub(super) async fn finding_items(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(id): ApiPath<Uuid>,
    ApiQuery(query): ApiQuery<ItemPageQuery>,
) -> Result<Json<FindingItemsPage>, HttpError> {
    Ok(Json(
        state
            .application
            .sync
            .store
            .finding_items(user.id, id, query.cursor)
            .await
            .map_err(ApplicationError::from)?,
    ))
}

#[utoipa::path(
    post, path = "/api/v1/sync/runs/{id}/resolve",
    tag = "synchronization",
    summary = "Resolve an uncertain write",
    description = "Choose `check_again` to read the provider's current state or `acknowledge` to record \
        that the outcome is unknown. Neither action resends the write.",
    params(("id" = Uuid, Path, description = "Synchronization run ID.")),
    request_body = ResolveAttempt,
    responses(
        (status = 200, description = "The run after recording the decision.", body = RunDetail),
        (status = 400, description = "The run ID or attempt details are invalid.", body = ErrorResponse),
        (status = 409, description = "The attempt number or write status has changed.", body = ErrorResponse)
    )
)]
pub(super) async fn resolve_attempt(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(id): ApiPath<Uuid>,
    JsonBody(request): JsonBody<ResolveAttempt>,
) -> Result<Json<RunDetail>, HttpError> {
    Ok(Json(RunDetail::from_run(
        state
            .application
            .sync
            .store
            .resolve_attempt(
                user.id,
                id,
                request.write,
                request.attempt,
                request.action.into(),
            )
            .await
            .map_err(ApplicationError::from)?,
        state.public_url(),
    )))
}

#[utoipa::path(
    post, path = "/api/v1/sync/runs/{id}/review",
    tag = "synchronization",
    summary = "Review selected writes",
    description = "Review up to 1,000 writes together. Confirm each entry removal separately. Approval fails for the \
        entire selection if any target is missing, locked or has changed since planning.",
    params(("id" = Uuid, Path, description = "Synchronization run ID.")),
    request_body = Review,
    responses(
        (status = 200, description = "The updated run. Approved writes are queued for delivery.", body = RunDetail),
        (
            status = 400,
            description = "The selection is invalid or the plan needs a fresh review.",
            body = ErrorResponse
        ),
        (status = 409, description = "The run is no longer open for review.", body = ErrorResponse)
    )
)]
pub(super) async fn review(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(id): ApiPath<Uuid>,
    JsonBody(review): JsonBody<Review>,
) -> Result<Json<RunDetail>, HttpError> {
    Ok(Json(RunDetail::from_run(
        state
            .application
            .sync
            .store
            .review(
                user.id,
                id,
                review.review_token,
                review.writes.as_deref(),
                review.decision,
            )
            .await
            .map_err(ApplicationError::from)?,
        state.public_url(),
    )))
}

#[utoipa::path(
    post, path = "/api/v1/sync/recoveries", tag = "synchronization",
    summary = "Preview an undo or restore",
    description = "Queues a fresh comparison. Every proposed recovery requires review.",
    request_body = RecoveryRequest,
    responses(
        (status = 200, description = "The queued comparison.", body = RunDetail),
        (status = 400, description = "The recovery target is unavailable.", body = ErrorResponse)
    )
)]
pub(super) async fn recover(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    JsonBody(request): JsonBody<RecoveryRequest>,
) -> Result<Json<RunDetail>, HttpError> {
    Ok(Json(RunDetail::from_run(
        state
            .application
            .sync
            .store
            .queue_recovery(user.id, request)
            .await
            .map_err(ApplicationError::from)?,
        state.public_url(),
    )))
}

#[utoipa::path(
    post, path = "/api/v1/sync/runs/{id}/cancel",
    tag = "synchronization",
    summary = "Cancel a run",
    description = "Stops planning and cancels unsent writes. Requests already sent to providers may \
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
    Extension(user): Extension<User>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<StatusCode, HttpError> {
    state
        .application
        .sync
        .store
        .cancel(user.id, id)
        .await
        .map_err(ApplicationError::from)?;
    Ok(StatusCode::NO_CONTENT)
}
