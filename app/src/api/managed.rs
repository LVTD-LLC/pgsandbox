//! Only authenticated owners reach the worker. No user-supplied host, path or tenant ID.
use super::{ApiError, ApiUser, SharedState, json_response};
use app_auth::User;
use axum::{
    Json,
    extract::{Path, Request, State},
    http::{Method, StatusCode, header},
    response::Response,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;
use uuid::Uuid;

/// Where the isolated worker listens. Only tests point anywhere else.
const WORKER: &str = "https://10.10.10.30:8443";

pub struct Config {
    client: reqwest::Client,
    token: String,
    base: String,
}
impl Config {
    pub fn from_env() -> anyhow::Result<Option<Self>> {
        let token = std::env::var("PGBOX_TOKEN").unwrap_or_default();
        if token.is_empty() {
            return Ok(None);
        }
        let client = reqwest::Client::builder()
            .http1_only()
            .no_proxy()
            .tls_certs_only([reqwest::Certificate::from_pem(include_bytes!("../worker.crt"))?])
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(std::time::Duration::from_secs(4))
            .build()?;
        Ok(Some(Self { client, token, base: WORKER.to_owned() }))
    }

    /// A worker at `base` reached without the pinned certificate: for tests
    /// that stand a double in for the worker. Production always uses [`Self::from_env`].
    pub fn at(base: &str, token: &str) -> anyhow::Result<Self> {
        let client = reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).build()?;
        Ok(Self { client, token: token.to_owned(), base: base.trim_end_matches('/').to_owned() })
    }
}

fn unavailable() -> ApiError {
    ApiError::status(StatusCode::SERVICE_UNAVAILABLE, "Worker unavailable.")
}
fn request(state: &SharedState, owner: Uuid, method: Method, path: &str) -> Result<reqwest::RequestBuilder, ApiError> {
    let worker = state.managed.as_ref().ok_or_else(unavailable)?;
    Ok(worker.client.request(method, format!("{}/{owner}/{path}", worker.base)).bearer_auth(&worker.token))
}

/// The worker's JSON answer, or the error a caller can act on.
async fn fetch(req: reqwest::RequestBuilder) -> Result<Value, ApiError> {
    let res = req.timeout(std::time::Duration::from_secs(50)).send().await.map_err(|_| unavailable())?;
    let status = res.status();
    if !status.is_success() {
        let message = match status {
            StatusCode::NOT_FOUND => "Not found.",
            StatusCode::CONFLICT => "Template already exists.",
            StatusCode::BAD_REQUEST => "Check name, version, extensions and TTL.",
            StatusCode::PAYLOAD_TOO_LARGE => "Request exceeds 1 MiB.",
            StatusCode::UNPROCESSABLE_ENTITY => "SQL failed or exceeded its time limit.",
            StatusCode::TOO_MANY_REQUESTS => "Worker busy or quota reached.",
            _ => return Err(unavailable()),
        };
        return Err(ApiError::status(status, message));
    }
    serde_json::from_slice(&res.bytes().await.map_err(|_| unavailable())?).map_err(|_| unavailable())
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Template {
    name: String,
    #[serde(default)]
    sql: String,
    version: Option<u8>,
    #[serde(default)]
    extensions: Vec<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Sandbox {
    template: Option<String>,
    version: Option<u8>,
    #[serde(default)]
    extensions: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ttl_seconds: Option<u32>,
}

fn parsed<T>(body: Result<Json<T>, axum::extract::rejection::JsonRejection>) -> Result<T, ApiError> {
    body.map(|Json(input)| input)
        .map_err(|_| ApiError::status(StatusCode::BAD_REQUEST, "Expected a valid JSON object."))
}

fn post(
    state: &SharedState,
    owner: Uuid,
    path: &str,
    body: &impl Serialize,
) -> Result<reqwest::RequestBuilder, ApiError> {
    Ok(request(state, owner, Method::POST, path)?
        .header(header::CONTENT_TYPE, "application/json")
        .body(serde_json::to_string(body).map_err(|_| unavailable())?))
}

// ---------------------------------------------------------------------------
// The operations. The JSON API, the MCP tools and the dashboard all call these,
// so the three never disagree about what an account can do.
// ---------------------------------------------------------------------------

/// Start a temporary Postgres cluster. The result carries the only copy of its password.
pub async fn create_sandbox(state: &SharedState, user: &User, input: &Sandbox) -> Result<Value, ApiError> {
    let created = fetch(post(state, user.id, "sandboxes", input)?).await?;
    #[cfg(feature = "posthog-product")]
    state.track(user, "sandbox created", serde_json::json!({}));
    // Reporting errors must not discard one-time credentials or encourage retries.
    if record_creation(&state.pool).await.is_err() {
        tracing::warn!("Failed to count hosted database creation");
    }
    Ok(created)
}

/// The account's running databases: `{"sandboxes": [{id, version, expires_at}]}`.
pub async fn list_sandboxes(state: &SharedState, owner: Uuid) -> Result<Value, ApiError> {
    fetch(request(state, owner, Method::GET, "sandboxes")?).await
}

pub async fn delete_sandbox(state: &SharedState, owner: Uuid, id: Uuid) -> Result<Value, ApiError> {
    fetch(request(state, owner, Method::DELETE, &format!("sandboxes/{id}"))?).await
}

/// Build a reusable snapshot from plain SQL.
pub async fn build_template(state: &SharedState, owner: Uuid, input: &Template) -> Result<Value, ApiError> {
    fetch(post(state, owner, "templates", input)?).await
}

/// The account's snapshots: `{"templates": [{name, version}]}`.
pub async fn list_templates(state: &SharedState, owner: Uuid) -> Result<Value, ApiError> {
    fetch(request(state, owner, Method::GET, "templates")?).await
}

pub async fn delete_template(state: &SharedState, owner: Uuid, name: &str) -> Result<Value, ApiError> {
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err(ApiError::status(StatusCode::BAD_REQUEST, "Invalid template name."));
    }
    fetch(request(state, owner, Method::DELETE, &format!("templates/{name}"))?).await
}

fn ok(value: Value) -> Response {
    json_response(StatusCode::OK, value)
}

impl Sandbox {
    pub fn new(
        template: Option<String>,
        version: Option<u8>,
        extensions: Vec<String>,
        ttl_seconds: Option<u32>,
    ) -> Self {
        Self { template, version, extensions, ttl_seconds }
    }
}

impl Template {
    pub fn new(name: String, sql: String, version: Option<u8>, extensions: Vec<String>) -> Self {
        Self { name, sql, version, extensions }
    }
}

/// Create a temporary Postgres cluster. Save the password now; it is not shown again.
#[utoipa::path(post,path="/sandboxes",request_body=Sandbox,security(("api_key"=[])),responses((status=200,description="Credentials and connection path")))]
async fn create(
    State(s): State<SharedState>,
    ApiUser(u): ApiUser,
    body: Result<Json<Sandbox>, axum::extract::rejection::JsonRejection>,
) -> Result<Response, ApiError> {
    Ok(ok(create_sandbox(&s, &u, &parsed(body)?).await?))
}
/// Build a reusable snapshot from plain SQL.
#[utoipa::path(post,path="/templates",request_body=Template,security(("api_key"=[])),responses((status=200,description="Snapshot ready")))]
async fn build(
    State(s): State<SharedState>,
    ApiUser(u): ApiUser,
    body: Result<Json<Template>, axum::extract::rejection::JsonRejection>,
) -> Result<Response, ApiError> {
    Ok(ok(build_template(&s, u.id, &parsed(body)?).await?))
}
/// List your active databases.
#[utoipa::path(get,path="/sandboxes",security(("api_key"=[])),responses((status=200,description="Active databases")))]
async fn list(State(s): State<SharedState>, ApiUser(u): ApiUser) -> Result<Response, ApiError> {
    Ok(ok(list_sandboxes(&s, u.id).await?))
}
/// List your snapshots.
#[utoipa::path(get,path="/templates",security(("api_key"=[])),responses((status=200,description="Templates")))]
async fn templates(State(s): State<SharedState>, ApiUser(u): ApiUser) -> Result<Response, ApiError> {
    Ok(ok(list_templates(&s, u.id).await?))
}
/// Destroy a database before expiry.
#[utoipa::path(delete,path="/sandboxes/{id}",security(("api_key"=[])),responses((status=200,description="Deleted")))]
async fn remove(State(s): State<SharedState>, ApiUser(u): ApiUser, Path(id): Path<Uuid>) -> Result<Response, ApiError> {
    Ok(ok(delete_sandbox(&s, u.id, id).await?))
}
/// Delete a snapshot without affecting running copies.
#[utoipa::path(delete,path="/templates/{name}",security(("api_key"=[])),responses((status=200,description="Deleted")))]
async fn drop_template(
    State(s): State<SharedState>,
    ApiUser(u): ApiUser,
    Path(name): Path<String>,
) -> Result<Response, ApiError> {
    Ok(ok(delete_template(&s, u.id, &name).await?))
}
/// Tunnel PostgreSQL protocol bytes in binary WebSocket frames.
#[utoipa::path(get,path="/sandboxes/{id}/connect",security(("api_key"=[])),responses((status=101,description="WebSocket connection")))]
async fn connect(
    State(s): State<SharedState>,
    ApiUser(u): ApiUser,
    Path(id): Path<Uuid>,
    mut req: Request,
) -> Result<Response, ApiError> {
    let bad = || ApiError::status(StatusCode::BAD_REQUEST, "Expected a WebSocket upgrade.");
    if !req.headers().get(header::UPGRADE).is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"websocket")) {
        return Err(bad());
    }
    let res = request(&s, u.id, Method::GET, &format!("sandboxes/{id}/connect"))?
        .header(header::CONNECTION, "Upgrade")
        .header(header::UPGRADE, "websocket")
        .header(header::SEC_WEBSOCKET_VERSION, "13")
        .header(header::SEC_WEBSOCKET_KEY, req.headers().get(header::SEC_WEBSOCKET_KEY).ok_or_else(bad)?)
        .send()
        .await
        .map_err(|_| unavailable())?;
    if res.status() != StatusCode::SWITCHING_PROTOCOLS {
        return Err(ApiError::status(StatusCode::NOT_FOUND, "No active sandbox."));
    }
    let accept = res.headers().get(header::SEC_WEBSOCKET_ACCEPT).ok_or_else(unavailable)?.clone();
    let mut upstream = res.upgrade().await.map_err(|_| unavailable())?;
    let upgrade = hyper::upgrade::on(&mut req);
    tokio::spawn(async move {
        if let Ok(stream) = upgrade.await {
            let mut client = hyper_util::rt::TokioIo::new(stream);
            let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
        }
    });
    Response::builder()
        .status(StatusCode::SWITCHING_PROTOCOLS)
        .header(header::CONNECTION, "Upgrade")
        .header(header::UPGRADE, "websocket")
        .header(header::SEC_WEBSOCKET_ACCEPT, accept)
        .body(axum::body::Body::empty())
        .map_err(|_| unavailable())
}

pub(super) fn routes() -> utoipa_axum::router::OpenApiRouter<SharedState> {
    use utoipa_axum::routes;
    utoipa_axum::router::OpenApiRouter::new()
        .routes(routes!(list, create))
        .routes(routes!(templates, build))
        .routes(routes!(remove))
        .routes(routes!(drop_template))
        .routes(routes!(connect))
}

async fn record_creation(pool: &sqlx::PgPool) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO sandbox_counts (day, created) VALUES ((now() AT TIME ZONE 'UTC')::date, 1)
         ON CONFLICT (day) DO UPDATE SET created = sandbox_counts.created + 1"
    )
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[sqlx::test(migrations = "../migrations")]
    async fn concurrent_creates_share_one_daily_count(pool: sqlx::PgPool) {
        let (a, b) = tokio::join!(super::record_creation(&pool), super::record_creation(&pool));
        a.unwrap();
        b.unwrap();
        let counts = sqlx::query!("SELECT created FROM sandbox_counts").fetch_all(&pool).await.unwrap();
        assert_eq!(counts.len(), 1);
        assert_eq!(counts[0].created, 2);
    }
}
