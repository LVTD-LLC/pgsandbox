//! The waitlist: how people ask for access while sign-up is by invitation.
//!
//! `POST /waitlist` stores one row per email and queues two notifications to
//! the owner (email and Apprise), each its own job so one failing never
//! repeats the other. An admin invites an entry from `/admin`; the invitation
//! email carries a single-purpose link to `/sign-up?invite=…`, and only its
//! hash is stored. With [`Config::invite_only`] off, sign-up is open and the
//! waitlist page still works as a contact list.
use crate::views::{self, Page};
use crate::{AppError, SharedState, routes::html};
use app_auth::{CurrentUser, MaybeUser, users};
use axum::extract::{Form, Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

pub const PATH: &str = "/waitlist";
/// Longest note we keep; the form enforces the same limit in the browser.
pub const USE_CASE_MAX: usize = 1000;

/// Read once at startup. Everything is off in tests and local development
/// unless set, so `build` gives an open sign-up with no outbound calls.
#[derive(Clone, Default)]
pub struct Config {
    /// `SIGNUP_MODE=invite` (the default in `main`): accounts need an invitation.
    pub invite_only: bool,
    /// `WAITLIST_NOTIFY_EMAIL`: who hears about each new entry, and the
    /// Reply-To on invitations so answers reach a person.
    pub notify_email: Option<String>,
    /// `APPRISE_NOTIFY_URL`: an Apprise API `/notify/<key>` endpoint. Basic
    /// credentials may be given in the URL; they are sent as a header.
    pub apprise: Option<Apprise>,
}

#[derive(Clone)]
pub struct Apprise {
    http: reqwest::Client,
    url: reqwest::Url,
    user: String,
    password: Option<String>,
}

impl Apprise {
    pub fn new(raw: &str) -> anyhow::Result<Self> {
        let mut url = reqwest::Url::parse(raw).map_err(|_| anyhow::anyhow!("APPRISE_NOTIFY_URL is not a URL"))?;
        anyhow::ensure!(matches!(url.scheme(), "http" | "https"), "APPRISE_NOTIFY_URL must be http(s)");
        let decode = |value: &str| -> anyhow::Result<String> {
            let mut out = Vec::with_capacity(value.len());
            let mut bytes = value.bytes();
            while let Some(b) = bytes.next() {
                if b == b'%' {
                    let hex = [bytes.next().unwrap_or(b'x'), bytes.next().unwrap_or(b'x')];
                    let hex = std::str::from_utf8(&hex).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
                    out.push(hex.ok_or_else(|| anyhow::anyhow!("APPRISE_NOTIFY_URL has a bad escape"))?);
                } else {
                    out.push(b);
                }
            }
            String::from_utf8(out).map_err(|_| anyhow::anyhow!("APPRISE_NOTIFY_URL credentials are not UTF-8"))
        };
        let user = decode(url.username())?;
        let password = url.password().map(decode).transpose()?;
        // Keep credentials out of the request line and out of any error text.
        let _ = url.set_username("");
        let _ = url.set_password(None);
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self { http, url, user, password })
    }

    /// Errors carry the HTTP status only, never the URL, so jobs can log them.
    pub async fn notify(&self, title: &str, body: &str) -> anyhow::Result<()> {
        let mut request = self.http.post(self.url.clone()).form(&[("title", title), ("body", body)]);
        if !self.user.is_empty() {
            request = request.basic_auth(&self.user, self.password.as_deref());
        }
        let response = request.send().await.map_err(|_| anyhow::anyhow!("notification transport failed"))?;
        anyhow::ensure!(response.status().is_success(), "notification was not accepted (HTTP {})", response.status());
        Ok(())
    }
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let get = |name| std::env::var(name).unwrap_or_default().trim().to_owned();
        let invite_only = match get("SIGNUP_MODE").as_str() {
            "" | "invite" => true,
            "open" => false,
            other => anyhow::bail!("SIGNUP_MODE must be `invite` or `open`, not {other:?}"),
        };
        let notify_email = match get("WAITLIST_NOTIFY_EMAIL") {
            value if value.is_empty() => None,
            value => Some(
                users::normalize_email(&value)
                    .ok_or_else(|| anyhow::anyhow!("WAITLIST_NOTIFY_EMAIL is not an email address"))?,
            ),
        };
        let apprise = match get("APPRISE_NOTIFY_URL") {
            value if value.is_empty() => None,
            value => Some(Apprise::new(&value)?),
        };
        Ok(Self { invite_only, notify_email, apprise })
    }
}

pub struct Entry {
    pub id: Uuid,
    pub email: String,
    pub use_case: String,
    pub created_at: OffsetDateTime,
    pub invited_at: Option<OffsetDateTime>,
    /// An account with this email exists.
    pub joined: bool,
}

/// Newest first, for the admin page.
pub async fn list(pool: &PgPool, limit: i64) -> Result<Vec<Entry>, sqlx::Error> {
    sqlx::query_as!(
        Entry,
        r#"SELECT w.id, w.email, w.use_case, w.created_at, w.invited_at,
                  EXISTS (SELECT 1 FROM users u WHERE u.email = w.email) AS "joined!"
           FROM waitlist_entries w ORDER BY w.created_at DESC, w.id DESC LIMIT $1"#,
        limit
    )
    .fetch_all(pool)
    .await
}

pub async fn get(pool: &PgPool, id: Uuid) -> Result<Option<Entry>, sqlx::Error> {
    sqlx::query_as!(
        Entry,
        r#"SELECT w.id, w.email, w.use_case, w.created_at, w.invited_at,
                  EXISTS (SELECT 1 FROM users u WHERE u.email = w.email) AS "joined!"
           FROM waitlist_entries w WHERE w.id = $1"#,
        id
    )
    .fetch_optional(pool)
    .await
}

/// Store the entry and queue the owner's notifications in one transaction.
/// Returns `false` when the email was already on the list; nothing is queued then.
pub async fn join(pool: &PgPool, email: &str, use_case: &str) -> anyhow::Result<bool> {
    let mut tx = pool.begin().await?;
    let id = Uuid::now_v7();
    let inserted = sqlx::query!(
        "INSERT INTO waitlist_entries (id, email, use_case) VALUES ($1, $2, $3) ON CONFLICT (email) DO NOTHING",
        id,
        email,
        use_case
    )
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    if inserted {
        use crate::jobs::{NotifyWaitlistApprise, NotifyWaitlistEmail};
        app_core::jobs::enqueue(&mut *tx, &NotifyWaitlistEmail { entry_id: id }, Default::default()).await?;
        app_core::jobs::enqueue(&mut *tx, &NotifyWaitlistApprise { entry_id: id }, Default::default()).await?;
    }
    tx.commit().await?;
    Ok(inserted)
}

fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// A fresh invitation for the entry, replacing any earlier one. Returns the
/// token to put in the link; only its hash is stored.
pub async fn invite(pool: &PgPool, id: Uuid) -> anyhow::Result<Option<(String, String)>> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)?;
    let token = hex::encode(bytes);
    let row = sqlx::query!(
        "UPDATE waitlist_entries SET invite_hash = $2, invited_at = now() WHERE id = $1 RETURNING email",
        id,
        token_hash(&token)
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|row| (row.email, token)))
}

/// The email an invitation token was issued for. `None` once the token has
/// been replaced or its account exists: an invitation works until it is used.
pub async fn invited_email(pool: &PgPool, token: &str) -> Result<Option<String>, sqlx::Error> {
    if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(None);
    }
    Ok(sqlx::query!(
        "SELECT w.email FROM waitlist_entries w
         WHERE w.invite_hash = $1 AND NOT EXISTS (SELECT 1 FROM users u WHERE u.email = w.email)",
        token_hash(token)
    )
    .fetch_optional(pool)
    .await?
    .map(|row| row.email))
}

const COOKIE: &str = "invite";

/// Holds the invitation between the emailed link and the verified account.
/// `Lax` because the link is opened from a mail client; scoped to sign-up.
pub fn invite_cookie(token: &str, secure: bool) -> axum::http::HeaderValue {
    axum::http::HeaderValue::from_str(&format!(
        "{COOKIE}={token}; Path=/sign-up; HttpOnly; SameSite=Lax; Max-Age=86400{}",
        if secure { "; Secure" } else { "" }
    ))
    .expect("hex token")
}

pub fn invite_from(headers: &axum::http::HeaderMap) -> Option<&str> {
    headers
        .get_all(axum::http::header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|pair| pair.trim().strip_prefix("invite="))
}

pub fn invite_url(site_url: &str, token: &str) -> String {
    format!("{}/sign-up?invite={token}", site_url.trim_end_matches('/'))
}

#[derive(Deserialize)]
pub struct JoinForm {
    #[serde(default)]
    email: String,
    #[serde(default)]
    use_case: String,
    /// Filled in by the Turnstile widget; blank when Turnstile is off.
    #[serde(default, rename = "cf-turnstile-response")]
    turnstile: String,
}

fn render(
    state: &SharedState,
    user: Option<&app_auth::User>,
    status: StatusCode,
    email: &str,
    use_case: &str,
    error: Option<&str>,
) -> Response {
    let turnstile = state.turnstile.as_ref().map(crate::turnstile::Client::site_key);
    let body = maud::html! {
        (views::waitlist::form(email, use_case, error, turnstile))
        @if turnstile.is_some() { script defer src=(state.asset_url("bot-check.js")) data-api=(crate::turnstile::SCRIPT) {} }
    };
    html(status, views::layout(state, Page { title: views::waitlist::TITLE, path: PATH, user, body }))
}

pub fn page(state: &SharedState, user: Option<&app_auth::User>) -> maud::Markup {
    let turnstile = state.turnstile.as_ref().map(crate::turnstile::Client::site_key);
    let body = maud::html! {
        (views::waitlist::form("", "", None, turnstile))
        @if turnstile.is_some() { script defer src=(state.asset_url("bot-check.js")) data-api=(crate::turnstile::SCRIPT) {} }
    };
    views::layout(state, Page { title: views::waitlist::TITLE, path: PATH, user, body })
}

pub async fn submit(
    State(state): State<SharedState>,
    MaybeUser(user): MaybeUser,
    Form(form): Form<JoinForm>,
) -> Result<Response, AppError> {
    let use_case = form.use_case.trim();
    let reject =
        |status, message: &str| Ok(render(&state, user.as_ref(), status, &form.email, use_case, Some(message)));
    if let Some(turnstile) = &state.turnstile
        && !turnstile.verify(&form.turnstile).await
    {
        return reject(StatusCode::UNPROCESSABLE_ENTITY, "Please complete the security check and try again.");
    }
    let Some(email) = users::normalize_email(&form.email) else {
        return reject(StatusCode::UNPROCESSABLE_ENTITY, "Enter a valid email address.");
    };
    if use_case.chars().count() > USE_CASE_MAX {
        return reject(StatusCode::UNPROCESSABLE_ENTITY, "Keep the note under 1,000 characters.");
    }
    // The same answer whether or not the email was already listed.
    join(&state.pool, &email, use_case).await?;
    #[cfg(feature = "posthog-product")]
    if let Some(user) = &user {
        state.track(user, "waitlist joined", serde_json::json!({}));
    }
    let body = views::waitlist::joined(&email);
    Ok(html(
        StatusCode::OK,
        views::layout(&state, Page { title: "You're on the list", path: "", user: user.as_ref(), body }),
    ))
}

/// What happened to an invitation; the web page, the API and MCP all report it.
pub enum Invited {
    /// The link was emailed to this address.
    Sent(String),
    /// The link exists but its email was not accepted; inviting again resends.
    NotDelivered(String),
    Missing,
    /// No mail transport is configured.
    Unavailable,
}

/// Issue a fresh invitation for the entry and email it. Callers check the admin role.
pub async fn issue_invite(state: &SharedState, id: Uuid) -> anyhow::Result<Invited> {
    let Some(mail) = &state.email else { return Ok(Invited::Unavailable) };
    let Some((email, token)) = invite(&state.pool, id).await? else { return Ok(Invited::Missing) };
    let site = views::SITE_NAME;
    let text = format!(
        "Your {site} account is ready to create.\n\n{}\n\nThe link is for {email} and works until you have signed up. Reply to this email if anything is unclear.",
        invite_url(&state.cfg.site_url, &token)
    );
    let sent = mail
        .send_message_with_reply_to(
            &email,
            &format!("Your {site} invitation"),
            &text,
            state.waitlist.notify_email.as_deref(),
        )
        .await;
    if sent.is_err() {
        tracing::warn!("Invitation email delivery was not accepted");
        return Ok(Invited::NotDelivered(email));
    }
    Ok(Invited::Sent(email))
}

/// `POST /admin/waitlist/{id}/invite`: issue a fresh invitation and email it.
pub async fn send_invite(
    State(state): State<SharedState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Response, AppError> {
    crate::admin::require_admin(&user)?;
    let outcome = match issue_invite(&state, id).await? {
        Invited::Sent(_) => "sent",
        Invited::NotDelivered(_) => "failed",
        Invited::Missing => return Err(AppError::Status(StatusCode::NOT_FOUND, "No such waitlist entry.".into())),
        Invited::Unavailable => {
            return Err(AppError::Status(StatusCode::SERVICE_UNAVAILABLE, "Email delivery is not configured.".into()));
        }
    };
    Ok(Redirect::to(&format!("/admin?invite={outcome}#waitlist")).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apprise_credentials_leave_the_url() {
        let apprise = Apprise::new("https://bot:p%40ss%2Fword@apprise.example.com/notify/pgsandbox").unwrap();
        assert_eq!(apprise.url.as_str(), "https://apprise.example.com/notify/pgsandbox");
        assert_eq!(apprise.user, "bot");
        assert_eq!(apprise.password.as_deref(), Some("p@ss/word"));
        assert!(Apprise::new("ftp://example.com/notify/x").is_err());
        assert!(Apprise::new("not a url").is_err());
    }

    #[test]
    fn invite_links_point_at_sign_up() {
        assert_eq!(invite_url("https://example.com/", "abc"), "https://example.com/sign-up?invite=abc");
    }
}
