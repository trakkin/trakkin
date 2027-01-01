use axum::{
    Extension, Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::Response,
    routing::{delete, get, post, put},
};
use serde::Deserialize;
use trakkin_web::{ApiPath, JsonBody};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    http::{
        auth::{oidc_response, origin, session_token, sign_in_required},
        dto::auth::{Credentials, SignInRedirect},
        error::{HttpError, ProviderProblem},
        state::HttpState,
    },
    models::auth::{Account, AccountChange, OidcClient, User},
    services::auth::SignInSettings,
};

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(description = "A replacement password for an existing local login.")]
pub(super) struct ResetPassword {
    password: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[schema(description = "The administrator's current and replacement passwords.")]
pub(super) struct ChangePassword {
    current_password: String,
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
        .route("/api/v1/users/{user_id}", delete(delete_user))
        .route("/api/v1/users/{user_id}/access", put(update_user_access))
        .route("/api/v1/users/{user_id}/password", put(reset_password))
        .route("/api/v1/users/{user_id}/sessions", delete(revoke_sessions))
        .route("/api/v1/settings/sign-in", get(get_sign_in_settings))
        .route(
            "/api/v1/settings/sign-in/password",
            post(add_password).put(update_password),
        )
        .route(
            "/api/v1/settings/sign-in/oidc",
            post(connect_oidc).delete(disconnect_oidc),
        )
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
        (status = 400, description = "Invalid credentials or username already taken.", body = ProviderProblem)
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
    put, path = "/api/v1/users/{user_id}/access", tag = "authentication",
    summary = "Change user access",
    description = "Enables or disables sign-in and ends existing sessions. Workspace data is kept.",
    params(("user_id" = Uuid, Path, description = "Member account ID.")),
    request_body = AccountAccess,
    responses(
        (status = 204, description = "Access updated."),
        (status = 400, description = "Invalid account.", body = ProviderProblem),
        (status = 404, description = "The user does not exist.", body = ProviderProblem)
    )
)]
pub(super) async fn update_user_access(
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
    put, path = "/api/v1/users/{user_id}/password", tag = "authentication",
    summary = "Reset a local password",
    description = "Replaces a member's local password and ends all their sessions.",
    params(("user_id" = Uuid, Path, description = "Member account ID.")),
    request_body = ResetPassword,
    responses(
        (status = 204, description = "Password reset."),
        (status = 400, description = "Invalid account or password.", body = ProviderProblem),
        (status = 404, description = "The user does not exist.", body = ProviderProblem)
    )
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
    delete, path = "/api/v1/users/{user_id}/sessions", tag = "authentication",
    summary = "Sign out a member",
    description = "Revokes all sessions for the selected account.",
    params(("user_id" = Uuid, Path, description = "Member account ID.")),
    responses(
        (status = 204, description = "Sessions revoked."),
        (status = 400, description = "Invalid account.", body = ProviderProblem),
        (status = 404, description = "The user does not exist.", body = ProviderProblem)
    )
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
    delete, path = "/api/v1/users/{user_id}", tag = "authentication",
    summary = "Delete a user account",
    description = "Permanently removes a member and their workspace, connections and credentials.",
    params(("user_id" = Uuid, Path, description = "Member account ID.")),
    responses(
        (status = 204, description = "Account deleted."),
        (status = 400, description = "Invalid account.", body = ProviderProblem),
        (status = 404, description = "The user does not exist.", body = ProviderProblem)
    )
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

#[utoipa::path(
    get, path = "/api/v1/settings/sign-in",
    tag = "authentication",
    summary = "Read sign-in settings",
    description = "Lists the administrator's password status and instance identity provider.",
    responses(
        (status = 200, description = "Current sign-in settings.", body = SignInSettings)
    )
)]
pub(super) async fn get_sign_in_settings(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
) -> Result<Json<SignInSettings>, HttpError> {
    Ok(Json(
        state.application.auth.sign_in_settings(user.id).await?,
    ))
}

#[utoipa::path(
    post, path = "/api/v1/settings/sign-in/password",
    tag = "authentication",
    summary = "Add an administrator password",
    description = "Adds local sign-in to an administrator who currently uses only OpenID Connect.",
    request_body = Credentials,
    responses(
        (status = 204, description = "Password sign-in enabled.")
    )
)]
pub(super) async fn add_password(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    JsonBody(input): JsonBody<Credentials>,
) -> Result<StatusCode, HttpError> {
    state
        .application
        .auth
        .add_password(user.id, &input.username, input.password)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    put, path = "/api/v1/settings/sign-in/password", tag = "authentication",
    summary = "Change the administrator password",
    description = "Verifies the current password and ends the administrator's other sessions.",
    request_body = ChangePassword,
    responses(
        (status = 204, description = "Password changed."),
        (status = 400, description = "Invalid current or replacement password.", body = ProviderProblem)
    )
)]
pub(super) async fn update_password(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    headers: HeaderMap,
    JsonBody(input): JsonBody<ChangePassword>,
) -> Result<StatusCode, HttpError> {
    let token = session_token(&headers).ok_or_else(sign_in_required)?;
    state
        .application
        .auth
        .change_password(user.id, token, input.current_password, input.password)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post, path = "/api/v1/settings/sign-in/oidc",
    tag = "authentication",
    summary = "Connect an identity provider",
    description = "Verify the provider before enabling it. The verified identity becomes another \
        way to sign in as this administrator.",
    request_body = OidcClient,
    responses(
        (status = 200, description = "Open the authorization URL in the same browser.", body = SignInRedirect)
    )
)]
pub(super) async fn connect_oidc(
    State(state): State<HttpState>,
    headers: HeaderMap,
    JsonBody(input): JsonBody<OidcClient>,
) -> Result<Response, HttpError> {
    let auth = &state.application.auth;
    let token = session_token(&headers).ok_or_else(sign_in_required)?;
    let authorization = auth.connect_oidc(token, origin(&headers), input).await?;
    Ok(oidc_response(auth, authorization))
}

#[utoipa::path(
    delete, path = "/api/v1/settings/sign-in/oidc",
    tag = "authentication",
    summary = "Disconnect the identity provider",
    description = "Requires an administrator password. Ends sessions created through this provider \
        without removing user data.",
    responses(
        (status = 204, description = "OpenID Connect disabled.")
    )
)]
pub(super) async fn disconnect_oidc(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
) -> Result<StatusCode, HttpError> {
    state.application.auth.disconnect_oidc(user.id).await?;
    Ok(StatusCode::NO_CONTENT)
}
