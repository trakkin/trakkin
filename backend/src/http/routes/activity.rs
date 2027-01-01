use axum::{Extension, Json, Router, extract::State, routing::get};
use serde::Deserialize;
use trakkin_web::{ApiPath, ApiQuery};
use uuid::Uuid;

use crate::{
    http::{
        dto::activity::{ActivityDetail, ActivityPage},
        error::{HttpError, ProviderProblem},
        state::HttpState,
    },
    models::auth::User,
    storage::activity::TimelineFilter,
};

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(super) struct ActivityQuery {
    /// Which events to include. Defaults to `highlights`.
    #[serde(default)]
    filter: TimelineFilter,
    /// Use `nextCursor` from the previous page to read older events.
    cursor: Option<Uuid>,
    /// Include events at or after this Unix time in milliseconds.
    from: Option<i64>,
    /// Exclude events at or after this Unix time in milliseconds.
    until: Option<i64>,
}

pub(super) fn router() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/activity", get(list_activity))
        .route("/api/v1/activity/{event_id}", get(get_activity))
}

#[utoipa::path(
    get, path = "/api/v1/activity",
    tag = "activity",
    summary = "Browse the activity timeline",
    description = "Events appear newest first. Use `from` and `until` to select a time range. By \
        default the timeline shows highlights.",
    params(ActivityQuery),
    responses(
        (status = 200, description = "Up to 50 timeline events.", body = ActivityPage),
        (status = 400, description = "The time range or a query parameter is invalid.", body = ProviderProblem)
    )
)]
pub(super) async fn list_activity(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiQuery(query): ApiQuery<ActivityQuery>,
) -> Result<Json<ActivityPage>, HttpError> {
    let page = state
        .application
        .activity
        .page(user.id, query.filter, query.cursor, query.from, query.until)
        .await?;
    Ok(Json(ActivityPage::from_page(page, state.public_url())))
}

#[utoipa::path(
    get, path = "/api/v1/activity/{event_id}",
    tag = "activity",
    summary = "Get the evidence for an activity",
    description = "The evidence depends on the event. For example, a field change can include both the \
        old and new observations.",
    params(
        ("event_id" = Uuid, Path, description = "Event ID from the activity timeline.")
    ),
    responses(
        (status = 200, description = "The event and any available evidence.", body = ActivityDetail),
        (status = 400, description = "A path parameter is invalid.", body = ProviderProblem),
        (status = 404, description = "The event was not found in this workspace.", body = ProviderProblem)
    )
)]
pub(super) async fn get_activity(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Json<ActivityDetail>, HttpError> {
    let detail = state.application.activity.detail(user.id, id).await?;
    Ok(Json(ActivityDetail::from_detail(
        detail,
        state.public_url(),
    )))
}
