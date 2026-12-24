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
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::sync::Arc;
use tower::ServiceExt;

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
    state_mut.managed = Some(app::api::managed::Config::at(&common::worker::double(), "worker-token").unwrap());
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
            "run_sql",
            "get_schema",
            "save_template",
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

#[sqlx::test(migrations = "../migrations")]
async fn a_database_can_be_queried_described_and_saved_through_both_doors(pool: PgPool) {
    let app = app(pool.clone());
    let (_, ann) = account_key(&pool, "ann@example.com").await;
    let (_, bob) = account_key(&pool, "bob@example.com").await;
    let created = tool(&app, &ann, "create_sandbox", json!({ "version": 17, "label": "pr-12 acme/shop" })).await;
    assert_eq!(created["isError"], false, "{created}");
    let id = created["structuredContent"]["id"].as_str().unwrap().to_owned();
    let path = format!("/api/v1/sandboxes/{id}");

    // The label travels to listings, so a person or agent can find the database a CI run kept.
    let (status, shown) = api(&app, Method::GET, &path, &ann, None).await;
    assert_eq!((status, shown["label"].as_str()), (StatusCode::OK, Some("pr-12 acme/shop")));
    assert_eq!(tool(&app, &ann, "list_sandboxes", json!({})).await["structuredContent"]["sandboxes"][0], shown);

    // SQL: the same rows through the API and the tool, and PostgreSQL's own words on failure.
    let query = json!({ "sql": "select id from orders" });
    let (status, rows) = api(&app, Method::POST, &format!("{path}/sql"), &ann, Some(query)).await;
    assert_eq!((status, rows["rows"].clone()), (StatusCode::OK, json!([["1"]])));
    let via_tool = tool(&app, &ann, "run_sql", json!({ "id": id, "sql": "select id from orders" })).await;
    assert_eq!(via_tool["structuredContent"], rows);
    assert!(via_tool["content"][0]["text"].as_str().unwrap().starts_with("SELECT 1: 1 rows"));
    let failed = tool(&app, &ann, "run_sql", json!({ "id": id, "sql": "select * from missing" })).await;
    assert_eq!((failed["isError"].clone(), failed["structuredContent"]["status"].clone()), (json!(true), json!(422)));
    let message = failed["content"][0]["text"].as_str().unwrap();
    assert!(
        message.contains("ERROR 42P01") && message.contains("does not exist") && message.contains("Position: 15"),
        "{message}"
    );
    let empty = tool(&app, &ann, "run_sql", json!({ "id": id, "sql": "  " })).await;
    assert_eq!(empty["structuredContent"]["status"], 400);

    // Schema: one parsed document, not a row of text.
    let (status, schema) = api(&app, Method::GET, &format!("{path}/schema"), &ann, None).await;
    assert_eq!((status, schema["tables"][0]["rows"].clone()), (StatusCode::OK, json!(2)));
    let described = tool(&app, &ann, "get_schema", json!({ "id": id })).await;
    assert_eq!(described["structuredContent"], schema);
    assert!(described["content"][0]["text"].as_str().unwrap().contains("1 tables"));

    // Saving replaces a template of the same name instead of refusing.
    for _ in 0..2 {
        let saved = tool(&app, &ann, "save_template", json!({ "id": id, "name": "shop-main" })).await;
        assert_eq!(saved["structuredContent"], json!({ "name": "shop-main", "version": 17 }));
    }
    let body = json!({ "name": "shop-main" });
    assert_eq!(api(&app, Method::POST, &format!("{path}/template"), &ann, Some(body)).await.0, StatusCode::OK);
    let (_, templates) = api(&app, Method::GET, "/api/v1/templates", &ann, None).await;
    assert_eq!(templates["templates"].as_array().unwrap().len(), 1);

    // Another account reaches none of it.
    for (name, arguments) in [
        ("run_sql", json!({ "id": id, "sql": "select 1" })),
        ("get_schema", json!({ "id": id })),
        ("save_template", json!({ "id": id, "name": "mine" })),
    ] {
        assert_eq!(tool(&app, &bob, name, arguments).await["structuredContent"]["status"], 404, "{name}");
    }
    assert_eq!(api(&app, Method::GET, &path, &bob, None).await.0, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = "../migrations")]
async fn a_database_token_reaches_its_own_database_and_nothing_else(pool: PgPool) {
    let app = app(pool.clone());
    let (_, ann) = account_key(&pool, "ann@example.com").await;
    let (_, first) = api(&app, Method::POST, "/api/v1/sandboxes", &ann, Some(json!({}))).await;
    let (_, second) = api(&app, Method::POST, "/api/v1/sandboxes", &ann, Some(json!({}))).await;
    let token = first["token"].as_str().unwrap().to_owned();
    assert!(token.starts_with("pgdb_") && token != second["token"].as_str().unwrap());
    let own = format!("/api/v1/sandboxes/{}", first["id"].as_str().unwrap());
    let other = format!("/api/v1/sandboxes/{}", second["id"].as_str().unwrap());

    // Its own database: read, query, describe.
    assert_eq!(api(&app, Method::GET, &own, &token, None).await.0, StatusCode::OK);
    let query = Some(json!({ "sql": "select 1" }));
    assert_eq!(api(&app, Method::POST, &format!("{own}/sql"), &token, query.clone()).await.0, StatusCode::OK);
    assert_eq!(api(&app, Method::GET, &format!("{own}/schema"), &token, None).await.0, StatusCode::OK);

    // Nothing else: not the sibling database, not the account, not templates, not MCP.
    assert_eq!(api(&app, Method::GET, &other, &token, None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(api(&app, Method::POST, &format!("{other}/sql"), &token, query).await.0, StatusCode::NOT_FOUND);
    assert_eq!(api(&app, Method::DELETE, &other, &token, None).await.0, StatusCode::NOT_FOUND);
    let save = Some(json!({ "name": "stolen" }));
    assert_eq!(api(&app, Method::POST, &format!("{own}/template"), &token, save).await.0, StatusCode::UNAUTHORIZED);
    for (method, path) in [
        (Method::GET, "/api/v1/me"),
        (Method::GET, "/api/v1/sandboxes"),
        (Method::POST, "/api/v1/sandboxes"),
        (Method::GET, "/api/v1/templates"),
        (Method::GET, "/api/v1/keys"),
        (Method::POST, "/mcp"),
    ] {
        assert_eq!(api(&app, method, path, &token, Some(json!({}))).await.0, StatusCode::UNAUTHORIZED, "{path}");
    }

    // A forged or altered token is refused before the worker is asked.
    let mut forged = token.clone();
    let last = if forged.ends_with('0') { '1' } else { '0' };
    forged.pop();
    forged.push(last);
    assert_eq!(api(&app, Method::GET, &own, &forged, None).await.0, StatusCode::UNAUTHORIZED);
    let swapped = token.replacen(
        &uuid::Uuid::parse_str(first["id"].as_str().unwrap()).unwrap().simple().to_string(),
        &uuid::Uuid::parse_str(second["id"].as_str().unwrap()).unwrap().simple().to_string(),
        1,
    );
    assert_eq!(api(&app, Method::GET, &other, &swapped, None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(api(&app, Method::GET, &own, "pgdb_short", None).await.0, StatusCode::UNAUTHORIZED);

    // It can delete its own database, after which it opens nothing.
    assert_eq!(api(&app, Method::DELETE, &own, &token, None).await.0, StatusCode::OK);
    assert_eq!(api(&app, Method::GET, &own, &token, None).await.0, StatusCode::NOT_FOUND);
    let (_, listed) = api(&app, Method::GET, "/api/v1/sandboxes", &ann, None).await;
    assert_eq!(listed["sandboxes"].as_array().unwrap().len(), 1);
}
