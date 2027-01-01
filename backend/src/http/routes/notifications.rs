use axum::{
    Extension, Json, Router,
    extract::State,
    routing::{get, post},
};

use crate::{
    http::{
        error::{ApiPath, ErrorResponse, HttpError, JsonBody},
        state::HttpState,
    },
    models::auth::User,
    models::notifications::{Notification, NotificationAction},
};

pub(super) fn router() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/notifications", get(list))
        .route("/api/v1/notifications/read", post(read))
        .route("/api/v1/notifications/clear", post(clear))
        .route("/api/v1/notifications/{id}", post(act))
}

#[utoipa::path(
    post, path = "/api/v1/notifications/clear",
    operation_id = "clear_notifications",
    tag = "notifications",
    summary = "Dismiss all notifications",
    description = "Dismisses all notices in this workspace, even those outside the latest 100. \
        Administrators also dismiss instance-wide notices.",
    responses(
        (status = 204, description = "All matching notices are dismissed."),
    )
)]
pub(super) async fn clear(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
) -> Result<axum::http::StatusCode, HttpError> {
    state.application.notifications.clear(&user).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post, path = "/api/v1/notifications/read",
    operation_id = "read_notifications",
    tag = "notifications",
    summary = "Mark notifications as read",
    description = "Send an array of up to 100 notification IDs. Unknown IDs and notifications already \
        marked as read have no effect.",
    request_body = Vec<String>,
    responses(
        (status = 204, description = "Matching notifications are marked as read."),
        (status = 400, description = "Expected an array of at most 100 IDs.", body = ErrorResponse)
    )
)]
pub(super) async fn read(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    JsonBody(ids): JsonBody<Vec<String>>,
) -> Result<axum::http::StatusCode, HttpError> {
    if ids.len() > 100 {
        return Err(HttpError::invalid_request(
            "At most 100 notifications can be marked as read",
        ));
    }
    state
        .application
        .notifications
        .mark_read(&user, &ids)
        .await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get, path = "/api/v1/notifications",
    operation_id = "list_notifications",
    tag = "notifications",
    summary = "List notifications",
    description = "Administrators also see instance-wide notices. Unresolved notices come first, with the most \
        recently updated first in each group. Dismissed notices do not appear.",
    responses(
        (status = 200, description = "Up to 100 visible notifications.", body = [Notification]),
    )
)]
pub(super) async fn list(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
) -> Result<Json<Vec<Notification>>, HttpError> {
    let mut notices = state.application.notifications.notifications(&user).await?;
    for notice in &mut notices {
        if let Some(href) = &mut notice.href
            && href.starts_with('/')
            && !href.starts_with("//")
        {
            href.insert_str(0, state.public_url().prefix());
        }
    }
    Ok(Json(notices))
}

#[utoipa::path(
    post, path = "/api/v1/notifications/{id}",
    operation_id = "act_notification",
    tag = "notifications",
    summary = "Mark a notification as read or dismiss it",
    description = "Use `read` to keep the notice in the list or `dismiss` to hide it. The underlying \
        issue can remain open in either case.",
    params(("id" = String, Path, description = "Notification ID.")),
    request_body = NotificationAction,
    responses(
        (status = 204, description = "The action was processed."),
        (status = 400, description = "The notice is unavailable or the action is invalid.", body = ErrorResponse)
    )
)]
pub(super) async fn act(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(id): ApiPath<String>,
    JsonBody(action): JsonBody<NotificationAction>,
) -> Result<axum::http::StatusCode, HttpError> {
    state
        .application
        .notifications
        .act(&user, &id, action)
        .await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}
