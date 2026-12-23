//! The JSON API and the MCP tools are two doors into the same operations.
//! These tests drive both against a stand-in for the isolated worker and
//! check that they agree, that accounts never see each other's resources,
//! and that neither door can mint credentials.
#![cfg(feature = "mcp")]
mod common;

use pgsandbox as app;

use app_core::Config;
use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

/// What the worker double remembers, keyed by owner.
#[derive(Default)]
struct Fleet {
    sandboxes: BTreeMap<String, Vec<Value>>,
    templates: BTreeMap<String, Vec<Value>>,
    next: u32,
}
type Worker = Arc<Mutex<Fleet>>;

async fn worker_call(
    State(fleet): State<Worker>,
    method: Method,
    headers: HeaderMap,
    Path(path): Path<String>,
    body: String,
) -> (StatusCode, String) {
    if headers.get(header::AUTHORIZATION).and_then(|value| value.to_str().ok()) != Some("Bearer worker-token") {
        return (StatusCode::UNAUTHORIZED, String::new());
    }
    let parts: Vec<&str> = path.split('/').collect();
    let (owner, kind, key) = (parts[0].to_owned(), parts[1], parts.get(2).copied());
    let mut fleet = fleet.lock().unwrap();
    let reply = |value: Value| (StatusCode::OK, value.to_string());
    match (method, kind, key) {
        (Method::GET, "sandboxes", None) => {
            reply(json!({ "sandboxes": fleet.sandboxes.get(&owner).cloned().unwrap_or_default() }))
        }
        (Method::GET, "templates", None) => {
            reply(json!({ "templates": fleet.templates.get(&owner).cloned().unwrap_or_default() }))
        }
        (Method::POST, "sandboxes", None) => {
            let input: Value = serde_json::from_str(&body).unwrap();
            if fleet.sandboxes.get(&owner).map_or(0, Vec::len) >= 3 {
                return (StatusCode::TOO_MANY_REQUESTS, String::new());
            }
            fleet.next += 1;
            let id = uuid::Uuid::from_u128(u128::from(fleet.next)).to_string();
            let version = input["version"].as_u64().unwrap_or(16);
            fleet
                .sandboxes
                .entry(owner)
                .or_default()
                .push(json!({ "id": id, "version": version, "expires_at": 2_000_000_000 }));
            reply(json!({
                "id": id, "version": version, "expires_at": 2_000_000_000, "password": "one-time-secret",
                "user": "tester", "database": "postgres", "connect_path": format!("/api/v1/sandboxes/{id}/connect"),
            }))
        }
        (Method::POST, "templates", None) => {
            let input: Value = serde_json::from_str(&body).unwrap();
            let templates = fleet.templates.entry(owner).or_default();
            if templates.iter().any(|template| template["name"] == input["name"]) {
                return (StatusCode::CONFLICT, String::new());
            }
            let template = json!({ "name": input["name"], "version": input["version"].as_u64().unwrap_or(16) });
            templates.push(template.clone());
            reply(template)
        }
        (Method::DELETE, kind, Some(key)) => {
            let (list, field) =
                if kind == "sandboxes" { (&mut fleet.sandboxes, "id") } else { (&mut fleet.templates, "name") };
            let items = list.entry(owner).or_default();
            let before = items.len();
            items.retain(|item| item[field] != key);
            if items.len() == before {
                return (StatusCode::NOT_FOUND, String::new());
            }
            reply(json!({ "deleted": true }))
        }
        _ => (StatusCode::BAD_REQUEST, String::new()),
    }
}

fn worker_double() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let listener = tokio::net::TcpListener::from_std(listener).unwrap();
    tokio::spawn(async move {
        let router = Router::new().route("/{*path}", axum::routing::any(worker_call)).with_state(Worker::default());
        axum::serve(listener, router).await.unwrap();
    });
    format!("http://{address}")
}

fn app(pool: PgPool) -> Router {
    let (mut state, router) = app::build(
        Config {
            bind_addr: "127.0.0.1:0".into(),
            site_url: "http://test.local".into(),
            database_url: String::new(),
            session_ttl_days: 30,
        },
        pool,
    );
    drop(router);
    let state_mut = Arc::get_mut(&mut state).unwrap();
    state_mut.managed = Some(app::api::managed::Config::at(&worker_double(), "worker-token").unwrap());
    state_mut.waitlist.notify_email = Some("owner@example.com".into());
    common::mail_app((state, Router::new())).1
}

async fn account_key(pool: &PgPool, email: &str) -> (app_auth::User, String) {
    let user = app_auth::users::sign_up(pool, email, "correct-horse".into()).await.unwrap();
    let (_, token) = app::api_keys::create(pool, user.id, "test").await.unwrap();
    (user, token)
}

async fn api(app: &Router, method: Method, path: &str, key: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut request =
        Request::builder().method(method).uri(path).header(header::AUTHORIZATION, format!("Bearer {key}"));
    if body.is_some() {
        request = request.header(header::CONTENT_TYPE, "application/json");
    }
    let body = body.map_or_else(Body::empty, |body| Body::from(body.to_string()));
    let response = app.clone().oneshot(request.body(body).unwrap()).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

/// Call one MCP tool and return its result object.
async fn tool(app: &Router, key: &str, name: &str, arguments: Value) -> Value {
    let rpc = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": arguments } });
    let (status, reply) = api(app, Method::POST, "/mcp", key, Some(rpc)).await;
    assert_eq!(status, StatusCode::OK, "{name}: {reply}");
    reply["result"].clone()
}

#[sqlx::test(migrations = "../migrations")]
async fn the_tool_catalogue_covers_the_site_but_cannot_mint_credentials(pool: PgPool) {
    let app = app(pool.clone());
    let (_, key) = account_key(&pool, "agent@example.com").await;
    let rpc = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} });
    let (_, reply) = api(&app, Method::POST, "/mcp", &key, Some(rpc)).await;
    let names: Vec<&str> =
        reply["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "get_account",
            "update_profile",
            "list_sandboxes",
            "create_sandbox",
            "delete_sandbox",
            "list_templates",
            "build_template",
            "delete_template",
            "list_api_keys",
            "revoke_api_key",
            "list_connected_apps",
            "disconnect_app",
            "list_waitlist",
            "invite_waitlist_entry",
        ]
    );
    // A token can give up access but never create more of it or change how the account signs in.
    for name in &names {
        for forbidden in ["create_api_key", "password", "passkey", "two_factor", "delete_account", "email"] {
            assert!(!name.contains(forbidden), "{name}");
        }
    }
    let (status, _) = api(&app, Method::POST, "/api/v1/keys", &key, Some(json!({ "name": "more" }))).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "the API cannot create keys either");
}

#[sqlx::test(migrations = "../migrations")]
async fn databases_and_templates_agree_across_the_api_and_mcp(pool: PgPool) {
    let app = app(pool.clone());
    let (_, ann) = account_key(&pool, "ann@example.com").await;
    let (_, bob) = account_key(&pool, "bob@example.com").await;

    // Build a template through MCP; the API lists it.
    let built =
        tool(&app, &ann, "build_template", json!({ "name": "orders-v1", "version": 17, "sql": "create table t()" }))
            .await;
    assert_eq!(built["isError"], false, "{built}");
    assert_eq!(built["structuredContent"], json!({ "name": "orders-v1", "version": 17 }));
    let (status, templates) = api(&app, Method::GET, "/api/v1/templates", &ann, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(templates, tool(&app, &ann, "list_templates", json!({})).await["structuredContent"]);
    assert_eq!(templates["templates"][0]["name"], "orders-v1");
    let again = tool(&app, &ann, "build_template", json!({ "name": "orders-v1" })).await;
    assert_eq!((again["isError"].clone(), again["structuredContent"]["status"].clone()), (json!(true), json!(409)));

    // Start one database through each door; both list the same two.
    let created = tool(&app, &ann, "create_sandbox", json!({ "template": "orders-v1", "ttl_seconds": 600 })).await;
    assert_eq!(created["isError"], false, "{created}");
    assert_eq!(created["structuredContent"]["password"], "one-time-secret");
    assert!(created["content"][0]["text"].as_str().unwrap().contains("only in this result"));
    let (status, second) = api(&app, Method::POST, "/api/v1/sandboxes", &ann, Some(json!({ "version": 18 }))).await;
    assert_eq!(status, StatusCode::OK);
    let (_, listed) = api(&app, Method::GET, "/api/v1/sandboxes", &ann, None).await;
    let via_tool = tool(&app, &ann, "list_sandboxes", json!({})).await;
    assert_eq!(listed, via_tool["structuredContent"]);
    assert_eq!(listed["sandboxes"].as_array().unwrap().len(), 2);
    assert!(via_tool["content"][0]["text"].as_str().unwrap().starts_with("2 of 3"));
    assert!(!listed.to_string().contains("one-time-secret"), "listings never repeat the password");
    let counted = sqlx::query_scalar!("SELECT created FROM sandbox_counts").fetch_one(&pool).await.unwrap();
    assert_eq!(counted, 2, "both doors count a creation");

    // Another account sees nothing and cannot delete what it does not own.
    assert_eq!(api(&app, Method::GET, "/api/v1/sandboxes", &bob, None).await.1, json!({ "sandboxes": [] }));
    assert_eq!(tool(&app, &bob, "list_templates", json!({})).await["structuredContent"], json!({ "templates": [] }));
    let id = created["structuredContent"]["id"].as_str().unwrap();
    let stolen = tool(&app, &bob, "delete_sandbox", json!({ "id": id })).await;
    assert_eq!((stolen["isError"].clone(), stolen["structuredContent"]["status"].clone()), (json!(true), json!(404)));

    // Delete one through each door.
    assert_eq!(
        tool(&app, &ann, "delete_sandbox", json!({ "id": id })).await["structuredContent"],
        json!({ "deleted": true })
    );
    let other = second["id"].as_str().unwrap();
    assert_eq!(api(&app, Method::DELETE, &format!("/api/v1/sandboxes/{other}"), &ann, None).await.0, StatusCode::OK);
    assert_eq!(tool(&app, &ann, "list_sandboxes", json!({})).await["structuredContent"], json!({ "sandboxes": [] }));
    assert_eq!(tool(&app, &ann, "delete_template", json!({ "name": "orders-v1" })).await["isError"], false);
    assert_eq!(api(&app, Method::DELETE, "/api/v1/templates/orders-v1", &ann, None).await.0, StatusCode::NOT_FOUND);

    // Bad input is an error the model can read, not a protocol failure.
    for (name, arguments) in [
        ("create_sandbox", json!({ "ttl": 5 })),
        ("create_sandbox", json!({ "version": "17" })),
        ("delete_sandbox", json!({ "id": "not-a-uuid" })),
        ("delete_sandbox", json!({})),
        ("delete_template", json!({ "name": "../etc" })),
        ("build_template", json!({ "sql": "select 1" })),
    ] {
        let refused = tool(&app, &ann, name, arguments.clone()).await;
        assert_eq!(refused["isError"], true, "{name} {arguments}");
        assert_eq!(refused["structuredContent"]["status"], 400, "{name} {arguments}");
    }
    // The fourth database is refused with the worker's quota answer.
    for _ in 0..3 {
        assert_eq!(tool(&app, &ann, "create_sandbox", json!({})).await["isError"], false);
    }
    let full = tool(&app, &ann, "create_sandbox", json!({})).await;
    assert_eq!((full["isError"].clone(), full["structuredContent"]["status"].clone()), (json!(true), json!(429)));
}

#[sqlx::test(migrations = "../migrations")]
async fn account_tools_match_their_endpoints(pool: PgPool) {
    let app = app(pool.clone());
    let (user, key) = account_key(&pool, "ann@example.com").await;
    let (_, other) = account_key(&pool, "bob@example.com").await;

    let renamed = tool(&app, &key, "update_profile", json!({ "name": "  Ann Lee  " })).await;
    assert_eq!(renamed["structuredContent"]["name"], "Ann Lee");
    let (status, me) = api(&app, Method::PATCH, "/api/v1/me", &key, Some(json!({ "name": "Ann" }))).await;
    assert_eq!((status, me["name"].as_str()), (StatusCode::OK, Some("Ann")));
    assert_eq!(me, api(&app, Method::GET, "/api/v1/me", &key, None).await.1);
    assert_eq!(me["email"], "ann@example.com", "a rename never touches the email");
    let too_long = json!({ "name": "x".repeat(101) });
    assert_eq!(
        api(&app, Method::PATCH, "/api/v1/me", &key, Some(too_long.clone())).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(tool(&app, &key, "update_profile", too_long).await["structuredContent"]["status"], 422);
    let with_email = json!({ "name": "Ann", "email": "new@example.com" });
    assert_eq!(api(&app, Method::PATCH, "/api/v1/me", &key, Some(with_email)).await.0, StatusCode::BAD_REQUEST);

    // Keys: listed without secrets, revocable, and only one's own.
    let (spare, _) = app::api_keys::create(&pool, user.id, "spare").await.unwrap();
    let (_, keys) = api(&app, Method::GET, "/api/v1/keys", &key, None).await;
    assert_eq!(keys, tool(&app, &key, "list_api_keys", json!({})).await["structuredContent"]);
    assert_eq!(keys["keys"].as_array().unwrap().len(), 2);
    assert!(!keys.to_string().contains(&key), "the listing never contains a secret");
    let theirs = tool(&app, &other, "revoke_api_key", json!({ "id": spare.id })).await;
    assert_eq!(theirs["structuredContent"]["status"], 404);
    assert_eq!(
        tool(&app, &key, "revoke_api_key", json!({ "id": spare.id })).await["structuredContent"],
        json!({ "revoked": true })
    );
    assert_eq!(
        api(&app, Method::DELETE, &format!("/api/v1/keys/{}", spare.id), &key, None).await.0,
        StatusCode::NOT_FOUND
    );

    // Connected apps: none yet, and an unknown id is not found through either door.
    assert_eq!(api(&app, Method::GET, "/api/v1/apps", &key, None).await.1, json!({ "apps": [] }));
    assert_eq!(tool(&app, &key, "list_connected_apps", json!({})).await["structuredContent"], json!({ "apps": [] }));
    let missing = uuid::Uuid::nil();
    assert_eq!(
        api(&app, Method::DELETE, &format!("/api/v1/apps/{missing}"), &key, None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(tool(&app, &key, "disconnect_app", json!({ "id": missing })).await["structuredContent"]["status"], 404);

    // Revoking the key in use ends the connection.
    let own = keys["keys"].as_array().unwrap().iter().find(|k| k["name"] == "test").unwrap()["id"].clone();
    assert_eq!(tool(&app, &key, "revoke_api_key", json!({ "id": own })).await["isError"], false);
    assert_eq!(api(&app, Method::GET, "/api/v1/me", &key, None).await.0, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "../migrations")]
async fn waitlist_tools_need_the_admin_role(pool: PgPool) {
    let app = app(pool.clone());
    let (_, user) = account_key(&pool, "user@example.com").await;
    let (admin, admin_key) = account_key(&pool, "admin@example.com").await;
    app::admin::set_admin(&pool, &admin.email, true).await.unwrap();
    app::waitlist::join(&pool, "dana@example.com", "agent tests").await.unwrap();

    assert_eq!(api(&app, Method::GET, "/api/v1/admin/waitlist", &user, None).await.0, StatusCode::FORBIDDEN);
    assert_eq!(tool(&app, &user, "list_waitlist", json!({})).await["structuredContent"]["status"], 403);
    let (status, listing) = api(&app, Method::GET, "/api/v1/admin/waitlist", &admin_key, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listing, tool(&app, &admin_key, "list_waitlist", json!({})).await["structuredContent"]);
    let entry = &listing["entries"][0];
    assert_eq!((entry["email"].as_str(), entry["status"].as_str()), (Some("dana@example.com"), Some("waiting")));
    assert_eq!(entry["use_case"], "agent tests");
    let id = entry["id"].clone();

    let refused = tool(&app, &user, "invite_waitlist_entry", json!({ "id": id })).await;
    assert_eq!(refused["structuredContent"]["status"], 403);
    assert!(common::mails(&app, "dana@example.com").await.is_empty());
    let invited = tool(&app, &admin_key, "invite_waitlist_entry", json!({ "id": id })).await;
    assert_eq!(invited["structuredContent"], json!({ "invited": true, "email": "dana@example.com" }));
    let path = format!("/api/v1/admin/waitlist/{}/invite", id.as_str().unwrap());
    assert_eq!(api(&app, Method::POST, &path, &admin_key, None).await.0, StatusCode::OK);
    let mails = common::mails(&app, "dana@example.com").await;
    assert_eq!(mails.len(), 2);
    assert!(mails[1].1.contains("http://test.local/sign-up?invite="));
    assert_eq!(common::reply_to(&app, "dana@example.com").await.as_deref(), Some("owner@example.com"));
    // The invitation link never travels back through the API or the tool.
    assert!(!invited.to_string().contains("invite="));
    let (_, listing) = api(&app, Method::GET, "/api/v1/admin/waitlist", &admin_key, None).await;
    assert_eq!(listing["entries"][0]["status"], "invited");
    let missing = format!("/api/v1/admin/waitlist/{}/invite", uuid::Uuid::nil());
    assert_eq!(api(&app, Method::POST, &missing, &admin_key, None).await.0, StatusCode::NOT_FOUND);
}
