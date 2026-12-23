//! The signed-in account over the API: profile name, API keys and connected
//! applications. Anything that changes how the account is reached (email,
//! password, passkeys, two-factor, new keys, deletion) stays in the browser,
//! where it is confirmed with a password or passkey: a leaked token can remove
//! access here but can never mint more.
use super::{ApiError, ApiUser, ErrorBody, SharedState, json_response};
use crate::api_keys;
use app_auth::User;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Deserialize;
use serde_json::{Value, json};
use time::format_description::well_known::Rfc3339;
use utoipa::ToSchema;
use uuid::Uuid;

fn stamp(at: time::OffsetDateTime) -> String {
    at.format(&Rfc3339).unwrap_or_default()
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfileUpdate {
    /// Up to 100 characters. An empty string clears the name.
    pub name: String,
}

/// Change the profile name and return the account as `GET /me` does.
pub async fn update_profile(state: &SharedState, user: &User, input: &ProfileUpdate) -> Result<Value, ApiError> {
    if let Err(message) = crate::settings::rename(&state.pool, user.id, &input.name).await? {
        return Err(ApiError::status(StatusCode::UNPROCESSABLE_ENTITY, message));
    }
    super::account_json(state, user).await
}

/// `{"keys": [...]}`: never the keys themselves, only what identifies them.
pub async fn list_keys(state: &SharedState, user: &User) -> Result<Value, ApiError> {
    let keys = api_keys::list_for_user(&state.pool, user.id).await?;
    Ok(json!({ "keys": keys.iter().map(|key| json!({
        "id": key.id, "name": key.name, "prefix": key.prefix,
        "created_at": stamp(key.created_at), "last_used_at": key.last_used_at.map(stamp),
    })).collect::<Vec<_>>() }))
}

pub async fn revoke_key(state: &SharedState, user: &User, id: Uuid) -> Result<Value, ApiError> {
    if !api_keys::revoke(&state.pool, id, user.id).await? {
        return Err(ApiError::status(StatusCode::NOT_FOUND, "No such API key."));
    }
    Ok(json!({ "revoked": true }))
}

/// `{"apps": [...]}`: applications holding an OAuth connection to this account.
pub async fn list_apps(state: &SharedState, user: &User) -> Result<Value, ApiError> {
    let grants = app_auth::oauth_server::grants_for_user(&state.pool, user.id).await?;
    Ok(json!({ "apps": grants.iter().map(|grant| json!({
        "id": grant.id, "name": grant.client_name, "url": grant.client_uri,
        "created_at": stamp(grant.created_at), "last_used_at": grant.last_used_at.map(stamp),
        "expires_at": stamp(grant.expires_at),
    })).collect::<Vec<_>>() }))
}

pub async fn disconnect_app(state: &SharedState, user: &User, id: Uuid) -> Result<Value, ApiError> {
    if !app_auth::oauth_server::revoke_grant(&state.pool, id, user.id).await? {
        return Err(ApiError::status(StatusCode::NOT_FOUND, "No such connected application."));
    }
    Ok(json!({ "disconnected": true }))
}

fn ok(value: Value) -> Response {
    json_response(StatusCode::OK, value)
}

/// Change the profile name.
#[utoipa::path(
    patch, path = "/me", tag = "account", operation_id = "update_profile", request_body = ProfileUpdate,
    security(("api_key" = [])),
    responses(
        (status = OK, description = "The updated account", body = super::Account),
        (status = UNPROCESSABLE_ENTITY, description = "The name is too long or has control characters", body = ErrorBody),
    ),
)]
pub(super) async fn patch_me(
    State(state): State<SharedState>,
    ApiUser(user): ApiUser,
    body: Result<Json<ProfileUpdate>, axum::extract::rejection::JsonRejection>,
) -> Result<Response, ApiError> {
    let Json(input) =
        body.map_err(|_| ApiError::status(StatusCode::BAD_REQUEST, "Expected a JSON object with a name."))?;
    Ok(ok(update_profile(&state, &user, &input).await?))
}

/// List API keys by name and prefix. Create keys in Settings.
#[utoipa::path(get, path = "/keys", tag = "account", operation_id = "list_api_keys", security(("api_key" = [])),
    responses((status = OK, description = "API keys, newest first")))]
async fn keys(State(state): State<SharedState>, ApiUser(user): ApiUser) -> Result<Response, ApiError> {
    Ok(ok(list_keys(&state, &user).await?))
}

/// Revoke an API key. Requests using it fail from now on.
#[utoipa::path(delete, path = "/keys/{id}", tag = "account", operation_id = "revoke_api_key", security(("api_key" = [])),
    responses((status = OK, description = "Revoked"), (status = NOT_FOUND, description = "No such key", body = ErrorBody)))]
async fn delete_key(
    State(state): State<SharedState>,
    ApiUser(user): ApiUser,
    Path(id): Path<Uuid>,
) -> Result<Response, ApiError> {
    Ok(ok(revoke_key(&state, &user, id).await?))
}

/// List applications connected through OAuth.
#[utoipa::path(get, path = "/apps", tag = "account", operation_id = "list_connected_apps", security(("api_key" = [])),
    responses((status = OK, description = "Connected applications, newest first")))]
async fn apps(State(state): State<SharedState>, ApiUser(user): ApiUser) -> Result<Response, ApiError> {
    Ok(ok(list_apps(&state, &user).await?))
}

/// Disconnect an application. Its tokens stop working.
#[utoipa::path(delete, path = "/apps/{id}", tag = "account", operation_id = "disconnect_app", security(("api_key" = [])),
    responses((status = OK, description = "Disconnected"), (status = NOT_FOUND, description = "No such application", body = ErrorBody)))]
async fn delete_app(
    State(state): State<SharedState>,
    ApiUser(user): ApiUser,
    Path(id): Path<Uuid>,
) -> Result<Response, ApiError> {
    Ok(ok(disconnect_app(&state, &user, id).await?))
}

pub(super) fn routes() -> utoipa_axum::router::OpenApiRouter<SharedState> {
    use utoipa_axum::routes;
    utoipa_axum::router::OpenApiRouter::new()
        .routes(routes!(keys))
        .routes(routes!(delete_key))
        .routes(routes!(apps))
        .routes(routes!(delete_app))
}
