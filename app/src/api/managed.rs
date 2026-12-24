//! Only authenticated owners reach the worker. No user-supplied host, path or tenant ID.
use super::{ApiError, ApiUser, SharedState, json_response};
use app_auth::User;
use axum::{
    Json,
    extract::{FromRequestParts, Path, Request, State},
    http::{Method, StatusCode, header, request::Parts},
    response::{IntoResponse, Response},
};
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;
use uuid::Uuid;

/// Where the isolated worker listens. Only tests point anywhere else.
const WORKER: &str = "https://10.10.10.30:8443";

/// Starts every database token, so the extractor can tell one from an API key.
pub const DATABASE_TOKEN_PREFIX: &str = "pgdb_";

pub struct Config {
    client: reqwest::Client,
    token: String,
    base: String,
    /// Signs database tokens. Derived from the worker token, so it needs no secret of its own.
    signing: [u8; 32],
}

fn signing_key(token: &str) -> [u8; 32] {
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(token.as_bytes()).expect("HMAC accepts any key length");
    mac.update(b"pgsandbox database token v1");
    mac.finalize().into_bytes().into()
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
        Ok(Some(Self { client, signing: signing_key(&token), token, base: WORKER.to_owned() }))
    }

    /// A worker at `base` reached without the pinned certificate: for tests
    /// that stand a double in for the worker. Production always uses [`Self::from_env`].
    pub fn at(base: &str, token: &str) -> anyhow::Result<Self> {
        let client = reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).build()?;
        Ok(Self {
            client,
            signing: signing_key(token),
            token: token.to_owned(),
            base: base.trim_end_matches('/').to_owned(),
        })
    }

    fn mac(&self, payload: &str) -> Hmac<sha2::Sha256> {
        let mut mac = Hmac::<sha2::Sha256>::new_from_slice(&self.signing).expect("HMAC accepts any key length");
        mac.update(payload.as_bytes());
        mac
    }

    /// A credential for one database: connect, run SQL, read the schema and
    /// delete it, until it expires. It cannot list, create or touch templates.
    fn database_token(&self, owner: Uuid, sandbox: Uuid, expires_at: u64) -> String {
        let payload = format!("{}{}{expires_at:x}", owner.simple(), sandbox.simple());
        let signature = self.mac(&payload).finalize().into_bytes();
        let signature: String = signature.iter().map(|byte| format!("{byte:02x}")).collect();
        format!("{DATABASE_TOKEN_PREFIX}{payload}_{signature}")
    }

    /// The owner and database a token was issued for, when it is genuine and unexpired.
    fn verify_database_token(&self, token: &str) -> Option<(Uuid, Uuid)> {
        let (payload, signature) = token.strip_prefix(DATABASE_TOKEN_PREFIX)?.split_once('_')?;
        if payload.len() < 65 || signature.len() != 64 || !payload.is_ascii() || !signature.is_ascii() {
            return None;
        }
        let signature: Vec<u8> =
            (0..32).map(|i| u8::from_str_radix(&signature[i * 2..i * 2 + 2], 16)).collect::<Result<_, _>>().ok()?;
        self.mac(payload).verify_slice(&signature).ok()?;
        let expires_at = u64::from_str_radix(&payload[64..], 16).ok()?;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
        if expires_at <= now {
            return None;
        }
        Some((Uuid::parse_str(&payload[..32]).ok()?, Uuid::parse_str(&payload[32..64]).ok()?))
    }
}

/// Who may act on a database: the account (API key or OAuth token) or the
/// holder of that one database's token.
pub struct Access {
    owner: Uuid,
    only: Option<Uuid>,
}

impl Access {
    /// The owner to act as for database `id`. A database token reaches no other database.
    fn owner_of(&self, id: Uuid) -> Result<Uuid, ApiError> {
        match self.only {
            Some(only) if only != id => Err(ApiError::status(StatusCode::NOT_FOUND, "Not found.")),
            _ => Ok(self.owner),
        }
    }
}

impl FromRequestParts<SharedState> for Access {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &SharedState) -> Result<Self, Self::Rejection> {
        let token = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().split_once(' '))
            .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
            .map(|(_, token)| token.trim())
            .filter(|token| token.starts_with(DATABASE_TOKEN_PREFIX));
        if let Some(token) = token {
            return match state.managed.as_ref().and_then(|worker| worker.verify_database_token(token)) {
                Some((owner, sandbox)) => Ok(Self { owner, only: Some(sandbox) }),
                None => Err(ApiError::status(
                    StatusCode::UNAUTHORIZED,
                    "This database token is invalid or the database has expired.",
                )
                .into_response()),
            };
        }
        let ApiUser(user) = ApiUser::from_request_parts(parts, state).await?;
        Ok(Self { owner: user.id, only: None })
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
    /// A note shown in listings, such as the pull request or task the database serves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label: Option<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Query {
    /// One or more SQL statements. The result of the last one is returned.
    sql: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SaveTemplate {
    /// The template to create or replace.
    name: String,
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
    let mut created = fetch(post(state, user.id, "sandboxes", input)?).await?;
    if let (Some(worker), Some(id), Some(expires_at)) = (
        state.managed.as_ref(),
        created["id"].as_str().and_then(|id| Uuid::parse_str(id).ok()),
        created["expires_at"].as_u64(),
    ) {
        created["token"] = Value::String(worker.database_token(user.id, id, expires_at));
    }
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

/// One running database: `{id, version, expires_at, label, template}`.
pub async fn get_sandbox(state: &SharedState, owner: Uuid, id: Uuid) -> Result<Value, ApiError> {
    fetch(request(state, owner, Method::GET, &format!("sandboxes/{id}"))?).await
}

/// Run SQL in a database as its own role: `{status, columns, rows, truncated}`,
/// every value as PostgreSQL text. A failing statement is a 422 carrying
/// PostgreSQL's own message, which is what the caller needs to fix it.
pub async fn run_sql(state: &SharedState, owner: Uuid, id: Uuid, sql: &str) -> Result<Value, ApiError> {
    if sql.trim().is_empty() {
        return Err(ApiError::status(StatusCode::BAD_REQUEST, "Provide SQL to run."));
    }
    let res = post(state, owner, &format!("sandboxes/{id}/sql"), &serde_json::json!({ "sql": sql }))?
        .timeout(std::time::Duration::from_secs(50))
        .send()
        .await
        .map_err(|_| unavailable())?;
    let status = res.status();
    let body: Value = serde_json::from_slice(&res.bytes().await.map_err(|_| unavailable())?).unwrap_or(Value::Null);
    match status {
        StatusCode::OK => Ok(body),
        StatusCode::UNPROCESSABLE_ENTITY => {
            let mut message = match body["sqlstate"].as_str() {
                Some(code) => format!("ERROR {code}: {}", body["error"].as_str().unwrap_or("query failed")),
                None => body["error"].as_str().unwrap_or("SQL failed or exceeded its 12 second limit.").to_owned(),
            };
            for (label, key) in [("Detail", "detail"), ("Hint", "hint"), ("Position", "position")] {
                if let Some(text) = body[key].as_str() {
                    message.push_str(&format!(" {label}: {text}"));
                }
            }
            Err(ApiError::status(status, message))
        }
        StatusCode::NOT_FOUND => Err(ApiError::status(status, "No running database with that id.")),
        StatusCode::BAD_REQUEST => Err(ApiError::status(status, "Provide SQL to run.")),
        StatusCode::PAYLOAD_TOO_LARGE => Err(ApiError::status(status, "Request exceeds 1 MiB.")),
        StatusCode::TOO_MANY_REQUESTS => Err(ApiError::status(status, "Worker busy. Retry shortly.")),
        _ => Err(unavailable()),
    }
}

/// Everything a migration can change, as one document: tables with exact row
/// counts, columns, constraints, indexes and triggers, plus views, enums,
/// functions and extensions. Sorted, so two documents compare directly.
pub async fn describe_schema(state: &SharedState, owner: Uuid, id: Uuid) -> Result<Value, ApiError> {
    let result = run_sql(state, owner, id, SCHEMA_SQL).await?;
    let schema = result["rows"][0][0].as_str().and_then(|text| serde_json::from_str::<Value>(text).ok());
    schema.ok_or_else(|| ApiError::status(StatusCode::UNPROCESSABLE_ENTITY, "The schema is too large to describe."))
}

/// Save a running database as a template, replacing one of the same name.
/// Open connections to the database drop while it restarts.
pub async fn save_template(state: &SharedState, owner: Uuid, id: Uuid, name: &str) -> Result<Value, ApiError> {
    fetch(post(state, owner, &format!("sandboxes/{id}/snapshot"), &serde_json::json!({ "name": name }))?).await
}

const SCHEMA_SQL: &str = include_str!("schema.sql");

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
        Self { template, version, extensions, ttl_seconds, label: None }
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
/// Destroy a database before expiry. Accepts the account key or the database's own token.
#[utoipa::path(delete,path="/sandboxes/{id}",security(("api_key"=[])),responses((status=200,description="Deleted")))]
async fn remove(State(s): State<SharedState>, access: Access, Path(id): Path<Uuid>) -> Result<Response, ApiError> {
    Ok(ok(delete_sandbox(&s, access.owner_of(id)?, id).await?))
}
/// One running database. Accepts the account key or the database's own token.
#[utoipa::path(get,path="/sandboxes/{id}",security(("api_key"=[])),responses((status=200,description="The database")))]
async fn show(State(s): State<SharedState>, access: Access, Path(id): Path<Uuid>) -> Result<Response, ApiError> {
    Ok(ok(get_sandbox(&s, access.owner_of(id)?, id).await?))
}
/// Run SQL and return the last statement's rows as text. Accepts the account key or the database's own token.
#[utoipa::path(post,path="/sandboxes/{id}/sql",request_body=Query,security(("api_key"=[])),responses((status=200,description="Status, columns and rows"),(status=422,description="PostgreSQL's error message")))]
async fn sql(
    State(s): State<SharedState>,
    access: Access,
    Path(id): Path<Uuid>,
    body: Result<Json<Query>, axum::extract::rejection::JsonRejection>,
) -> Result<Response, ApiError> {
    Ok(ok(run_sql(&s, access.owner_of(id)?, id, &parsed(body)?.sql).await?))
}
/// Tables with row counts, columns, constraints, indexes, views, enums, functions and extensions.
#[utoipa::path(get,path="/sandboxes/{id}/schema",security(("api_key"=[])),responses((status=200,description="The schema")))]
async fn schema(State(s): State<SharedState>, access: Access, Path(id): Path<Uuid>) -> Result<Response, ApiError> {
    Ok(ok(describe_schema(&s, access.owner_of(id)?, id).await?))
}
/// Save a running database as a template, replacing one of the same name.
#[utoipa::path(post,path="/sandboxes/{id}/template",request_body=SaveTemplate,security(("api_key"=[])),responses((status=200,description="Template saved")))]
async fn save(
    State(s): State<SharedState>,
    ApiUser(u): ApiUser,
    Path(id): Path<Uuid>,
    body: Result<Json<SaveTemplate>, axum::extract::rejection::JsonRejection>,
) -> Result<Response, ApiError> {
    Ok(ok(save_template(&s, u.id, id, &parsed(body)?.name).await?))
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
    access: Access,
    Path(id): Path<Uuid>,
    mut req: Request,
) -> Result<Response, ApiError> {
    let bad = || ApiError::status(StatusCode::BAD_REQUEST, "Expected a WebSocket upgrade.");
    if !req.headers().get(header::UPGRADE).is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"websocket")) {
        return Err(bad());
    }
    let res = request(&s, access.owner_of(id)?, Method::GET, &format!("sandboxes/{id}/connect"))?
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
        .routes(routes!(show, remove))
        .routes(routes!(sql))
        .routes(routes!(schema))
        .routes(routes!(save))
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
