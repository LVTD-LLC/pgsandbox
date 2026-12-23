//! Operator endpoints: the waitlist and its invitations. Every call checks the
//! admin role on the account behind the credential.
use super::{ApiError, ApiUser, ErrorBody, SharedState, json_response};
use crate::waitlist::{self, Invited};
use app_auth::User;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::{Value, json};
use time::format_description::well_known::Rfc3339;
use uuid::Uuid;

fn require_admin(user: &User) -> Result<(), ApiError> {
    if !user.is_admin {
        return Err(ApiError::status(StatusCode::FORBIDDEN, "Admin access required."));
    }
    Ok(())
}

/// `{"entries": [...]}`, newest first, with `status` of waiting, invited or joined.
pub async fn list_waitlist(state: &SharedState, user: &User) -> Result<Value, ApiError> {
    require_admin(user)?;
    let entries = waitlist::list(&state.pool, crate::admin::WAITLIST_SIZE).await?;
    let stamp = |at: time::OffsetDateTime| at.format(&Rfc3339).unwrap_or_default();
    Ok(json!({ "entries": entries.iter().map(|entry| json!({
        "id": entry.id, "email": entry.email, "use_case": entry.use_case,
        "created_at": stamp(entry.created_at), "invited_at": entry.invited_at.map(stamp),
        "status": if entry.joined { "joined" } else if entry.invited_at.is_some() { "invited" } else { "waiting" },
    })).collect::<Vec<_>>() }))
}

/// Email a fresh invitation; an earlier link for the same entry stops working.
pub async fn invite(state: &SharedState, user: &User, id: Uuid) -> Result<Value, ApiError> {
    require_admin(user)?;
    match waitlist::issue_invite(state, id).await? {
        Invited::Sent(email) => Ok(json!({ "invited": true, "email": email })),
        Invited::NotDelivered(_) => Err(ApiError::status(
            StatusCode::BAD_GATEWAY,
            "The invitation was created but its email was not accepted. Invite again to resend.",
        )),
        Invited::Missing => Err(ApiError::status(StatusCode::NOT_FOUND, "No such waitlist entry.")),
        Invited::Unavailable => {
            Err(ApiError::status(StatusCode::SERVICE_UNAVAILABLE, "Email delivery is not configured."))
        }
    }
}

/// List waitlist entries. Admin only.
#[utoipa::path(get, path = "/admin/waitlist", tag = "admin", operation_id = "list_waitlist", security(("api_key" = [])),
    responses((status = OK, description = "Entries, newest first"), (status = FORBIDDEN, description = "Not an admin", body = ErrorBody)))]
async fn entries(State(state): State<SharedState>, ApiUser(user): ApiUser) -> Result<Response, ApiError> {
    Ok(json_response(StatusCode::OK, list_waitlist(&state, &user).await?))
}

/// Email an invitation to a waitlist entry. Admin only.
#[utoipa::path(post, path = "/admin/waitlist/{id}/invite", tag = "admin", operation_id = "invite_waitlist_entry", security(("api_key" = [])),
    responses(
        (status = OK, description = "Invitation sent"),
        (status = FORBIDDEN, description = "Not an admin", body = ErrorBody),
        (status = NOT_FOUND, description = "No such entry", body = ErrorBody),
    ))]
async fn send(
    State(state): State<SharedState>,
    ApiUser(user): ApiUser,
    Path(id): Path<Uuid>,
) -> Result<Response, ApiError> {
    Ok(json_response(StatusCode::OK, invite(&state, &user, id).await?))
}

pub(super) fn routes() -> utoipa_axum::router::OpenApiRouter<SharedState> {
    use utoipa_axum::routes;
    utoipa_axum::router::OpenApiRouter::new().routes(routes!(entries)).routes(routes!(send))
}
