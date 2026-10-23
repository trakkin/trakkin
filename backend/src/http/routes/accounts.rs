use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{delete, get, put},
};
use serde::Deserialize;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    http::{
        dto::auth::Credentials,
        error::{ApiPath, ErrorResponse, HttpError, JsonBody},
        state::HttpState,
    },
    services::auth::{Account, AccountChange},
};

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(description = "A replacement password for an existing local login.")]
pub(super) struct ResetPassword {
    password: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(description = "Whether this account is blocked from signing in.")]
pub(super) struct AccountAccess {
    disabled: bool,
}

pub(super) fn router() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/users", get(list_users).post(create_user))
        .route("/api/v1/users/{id}", delete(delete_user))
        .route("/api/v1/users/{id}/access", put(set_user_access))
        .route("/api/v1/users/{id}/password", put(reset_password))
        .route("/api/v1/users/{id}/sessions", delete(revoke_sessions))
}

#[utoipa::path(
    get, path = "/api/v1/users", tag = "authentication",
    summary = "List user accounts",
    description = "Lists workspace owners with sign-in methods and active session counts.",
    responses((status = 200, description = "Accounts, administrator first.", body = [Account]))
)]
pub(super) async fn list_users(
    State(state): State<HttpState>,
) -> Result<Json<Vec<Account>>, HttpError> {
    Ok(Json(state.application.auth.accounts().await?))
}

#[utoipa::path(
    post, path = "/api/v1/users",
    tag = "authentication",
    summary = "Create a local account",
    description = "Creates a user with an empty library. Passwords must be at least 8 characters.",
    request_body = Credentials,
    responses(
        (status = 204, description = "Account created."),
        (status = 400, description = "Invalid credentials or username already taken.", body = ErrorResponse)
    )
)]
pub(super) async fn create_user(
    State(state): State<HttpState>,
    JsonBody(input): JsonBody<Credentials>,
) -> Result<StatusCode, HttpError> {
    state
        .application
        .auth
        .create_user(&input.username, input.password)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    put, path = "/api/v1/users/{id}/access", tag = "authentication",
    summary = "Change user access",
    description = "Enables or disables sign-in and ends existing sessions. Workspace data is kept.",
    params(("id" = Uuid, Path, description = "Member account ID.")),
    request_body = AccountAccess,
    responses((status = 204, description = "Access updated."),
              (status = 400, description = "Invalid account.", body = ErrorResponse))
)]
pub(super) async fn set_user_access(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
    JsonBody(input): JsonBody<AccountAccess>,
) -> Result<StatusCode, HttpError> {
    state
        .application
        .auth
        .change_account(id, AccountChange::Disable(input.disabled))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    put, path = "/api/v1/users/{id}/password", tag = "authentication",
    summary = "Reset a local password",
    description = "Replaces a member's local password and ends all their sessions.",
    params(("id" = Uuid, Path, description = "Member account ID.")),
    request_body = ResetPassword,
    responses((status = 204, description = "Password reset."),
              (status = 400, description = "Invalid account or password.", body = ErrorResponse))
)]
pub(super) async fn reset_password(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
    JsonBody(input): JsonBody<ResetPassword>,
) -> Result<StatusCode, HttpError> {
    state
        .application
        .auth
        .reset_password(id, input.password)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    delete, path = "/api/v1/users/{id}/sessions", tag = "authentication",
    summary = "Sign out a member",
    description = "Revokes all sessions for the selected account.",
    params(("id" = Uuid, Path, description = "Member account ID.")),
    responses((status = 204, description = "Sessions revoked."),
              (status = 400, description = "Invalid account.", body = ErrorResponse))
)]
pub(super) async fn revoke_sessions(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<StatusCode, HttpError> {
    state
        .application
        .auth
        .change_account(id, AccountChange::RevokeSessions)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    delete, path = "/api/v1/users/{id}", tag = "authentication",
    summary = "Delete a user account",
    description = "Permanently removes a member and their workspace, connections and credentials.",
    params(("id" = Uuid, Path, description = "Member account ID.")),
    responses((status = 204, description = "Account deleted."),
              (status = 400, description = "Invalid account.", body = ErrorResponse))
)]
pub(super) async fn delete_user(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<StatusCode, HttpError> {
    let connections = state
        .application
        .auth
        .change_account(id, AccountChange::Delete)
        .await?;
    state
        .application
        .connections
        .retire_deleted(connections)
        .await;
    Ok(StatusCode::NO_CONTENT)
}
