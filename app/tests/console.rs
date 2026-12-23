//! The signed-in product pages against a stand-in worker: what a person can
//! do in the dashboard matches what the API allows, a password is shown once,
//! and one account never sees another's databases.
#![cfg(feature = "api")]
mod common;

use pgsandbox as app;

use app_core::Config;
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use sqlx::PgPool;
use std::sync::Arc;
use tower::ServiceExt;

fn app(pool: PgPool, worker: bool, invite_only: bool) -> Router {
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
    if worker {
        state_mut.managed = Some(app::api::managed::Config::at(&common::worker::double(), "worker-token").unwrap());
    }
    state_mut.waitlist.invite_only = invite_only;
    common::mail_app((state, Router::new())).1
}

async fn session(pool: &PgPool, email: &str) -> (app_auth::User, String) {
    let user = app_auth::users::sign_up(pool, email, "correct-horse".into()).await.unwrap();
    let token = app_auth::sessions::create(pool, user.id, time::Duration::days(1)).await.unwrap();
    (user, format!("session={token}"))
}

async fn send(app: &Router, request: Request<Body>) -> (StatusCode, axum::http::HeaderMap, String) {
    let response = app.clone().oneshot(request).await.unwrap();
    let (status, headers) = (response.status(), response.headers().clone());
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8_lossy(&body).into_owned())
}

fn get(path: &str, cookie: Option<&str>) -> Request<Body> {
    let mut request = Request::get(path);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    request.body(Body::empty()).unwrap()
}

fn form(path: &str, body: &str, cookie: Option<&str>) -> Request<Body> {
    let mut request = Request::post(path)
        .header(header::ORIGIN, "http://test.local")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    request.body(Body::from(body.to_owned())).unwrap()
}

/// The id in the first delete form on a Databases page.
fn first_id(page: &str) -> String {
    page.split("name=\"id\" value=\"").nth(1).expect("a running database").split('"').next().unwrap().to_owned()
}

#[sqlx::test(migrations = "../migrations")]
async fn a_database_is_started_shown_once_and_deleted_from_the_dashboard(pool: PgPool) {
    let app = app(pool.clone(), true, true);
    let (_, ann) = session(&pool, "ann@example.com").await;
    let (_, bob) = session(&pool, "bob@example.com").await;

    for path in ["/dashboard", "/templates", "/connect"] {
        let (status, headers, _) = send(&app, get(path, None)).await;
        assert_eq!(status, StatusCode::SEE_OTHER, "{path}");
        assert!(headers[header::LOCATION].to_str().unwrap().starts_with("/sign-in"), "{path}");
    }
    let (status, _, page) = send(&app, get("/dashboard", Some(&ann))).await;
    assert_eq!(status, StatusCode::OK);
    assert!(page.contains("No databases are running.") && page.contains("0 of 3 running"));
    assert_eq!(page.matches("<h1").count(), 1);

    let (status, _, page) =
        send(&app, form("/dashboard", "action=create&minutes=10&version=18&extensions=citext", Some(&ann))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page.matches("one-time-secret").count(), 1, "the password is on the page once");
    assert!(page.contains("1 of 3 running") && page.contains("pg 18"));
    let id = first_id(&page);

    // Reloading never shows the password again, and nobody else sees the database.
    let (_, _, again) = send(&app, get("/dashboard", Some(&ann))).await;
    assert!(again.contains(&id) && !again.contains("one-time-secret"));
    let (_, _, theirs) = send(&app, get("/dashboard", Some(&bob))).await;
    assert!(!theirs.contains(&id) && theirs.contains("No databases are running."));
    let stolen = format!("action=delete&id={id}");
    let (status, _, _) = send(&app, form("/dashboard", &stolen, Some(&bob))).await;
    assert_eq!(status, StatusCode::SEE_OTHER, "deleting something already gone is not an error");
    assert!(send(&app, get("/dashboard", Some(&ann))).await.2.contains(&id), "but it deletes nothing of Ann's");

    // A cross-site post never reaches the handler.
    let foreign = Request::post("/dashboard")
        .header(header::ORIGIN, "https://evil.example")
        .header(header::COOKIE, &ann)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(stolen.clone()))
        .unwrap();
    assert_eq!(send(&app, foreign).await.0, StatusCode::FORBIDDEN);

    let (status, headers, _) = send(&app, form("/dashboard", &stolen, Some(&ann))).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers[header::LOCATION], "/dashboard?deleted=1");
    let (_, _, page) = send(&app, get("/dashboard?deleted=1", Some(&ann))).await;
    assert!(page.contains("The database was deleted.") && page.contains("No databases are running."));

    // The fourth database is refused in words, and a full account sees a disabled form.
    for _ in 0..3 {
        assert_eq!(send(&app, form("/dashboard", "action=create", Some(&ann))).await.0, StatusCode::OK);
    }
    let (_, _, full) = send(&app, get("/dashboard", Some(&ann))).await;
    assert!(full.contains("3 of 3 running") && full.contains("type=\"submit\" disabled"));
    let (status, _, page) = send(&app, form("/dashboard", "action=create", Some(&ann))).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(page.contains("You have reached a limit") && !page.contains("one-time-secret"));
}

#[sqlx::test(migrations = "../migrations")]
async fn templates_are_built_listed_and_deleted_with_the_draft_kept_on_refusal(pool: PgPool) {
    let app = app(pool.clone(), true, true);
    let (_, ann) = session(&pool, "ann@example.com").await;
    let (_, _, page) = send(&app, get("/templates", Some(&ann))).await;
    assert!(page.contains("No templates yet.") && page.contains("0 of 5 saved"));

    let build = "action=build&name=orders-v1&version=17&extensions=pgcrypto&sql=create+table+t%28id+int%29%3B";
    let (status, headers, _) = send(&app, form("/templates", build, Some(&ann))).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers[header::LOCATION], "/templates?built=orders-v1");
    let (_, _, page) = send(&app, get("/templates?built=orders-v1", Some(&ann))).await;
    assert!(page.contains("Template orders-v1 is ready.") && page.contains("1 of 5 saved") && page.contains("pg 17"));
    // The notice only ever repeats a well-formed name.
    let (_, _, odd) = send(&app, get("/templates?built=%3Cb%3Epwned", Some(&ann))).await;
    assert!(!odd.contains("pwned") && !odd.contains("is ready"));

    // The same name again is refused and nothing typed is lost.
    let (status, _, page) = send(&app, form("/templates", build, Some(&ann))).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(page.contains("already exists") && page.contains("value=\"orders-v1\""));
    assert!(page.contains("create table t(id int);") && page.contains("value=\"pgcrypto\" checked"));
    let big = format!("action=build&name=big-v1&sql={}", "x".repeat(app::console::WEB_SQL_MAX + 1));
    let (status, _, page) = send(&app, form("/templates", &big, Some(&ann))).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(page.contains("larger than this form accepts"));

    // The dashboard offers the template, and a database started from it reports its version.
    let (_, _, dashboard) = send(&app, get("/dashboard", Some(&ann))).await;
    assert!(dashboard.contains("<option value=\"orders-v1\">"));
    let (status, _, _) =
        send(&app, form("/dashboard", "action=create&template=orders-v1&version=18", Some(&ann))).await;
    assert_eq!(status, StatusCode::OK);

    let (status, headers, _) = send(&app, form("/templates", "action=delete&name=orders-v1", Some(&ann))).await;
    assert_eq!((status, headers[header::LOCATION].to_str().unwrap()), (StatusCode::SEE_OTHER, "/templates?deleted=1"));
    assert!(send(&app, get("/templates", Some(&ann))).await.2.contains("No templates yet."));
}

#[sqlx::test(migrations = "../migrations")]
async fn pages_stay_usable_when_the_database_service_is_unreachable(pool: PgPool) {
    let app = app(pool.clone(), false, true);
    let (user, ann) = session(&pool, "ann@example.com").await;
    for path in ["/dashboard", "/templates"] {
        let (status, _, page) = send(&app, get(path, Some(&ann))).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert!(page.contains("not reachable right now"), "{path}");
        assert!(page.contains("<aside class=\"app-side\""), "{path}");
    }
    let (status, _, page) = send(&app, form("/dashboard", "action=create", Some(&ann))).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(page.contains("Nothing was changed"));

    // Connect needs no worker: it names this site's MCP address and counts keys.
    let (_, _, page) = send(&app, get("/connect", Some(&ann))).await;
    assert!(page.contains("pgsandbox http://test.local/mcp") && page.contains("You have no API keys yet."));
    // The prompt an agent can follow on its own names this site and never asks for a key.
    let prompt = page.split("id=\"agent-prompt\">").nth(1).unwrap().split("</pre>").next().unwrap();
    assert!(prompt.contains("http://test.local/mcp") && prompt.contains("Do not ask me for an API key"));
    assert!(page.contains("data-copy=\"agent-prompt\"") && page.contains("/assets/copy.js"));
    app::api_keys::create(&pool, user.id, "ci").await.unwrap();
    assert!(send(&app, get("/connect", Some(&ann))).await.2.contains("You have 1 API key."));
}

#[sqlx::test(migrations = "../migrations")]
async fn the_landing_page_asks_for_the_right_thing_in_each_sign_up_mode(pool: PgPool) {
    let invite = app(pool.clone(), false, true);
    let (_, _, home) = send(&invite, get("/", None)).await;
    assert_eq!(home.matches("<h1").count(), 1);
    assert_eq!(
        home.matches("<form class=\"join\" method=\"post\" action=\"/waitlist\"").count(),
        2,
        "hero and closing"
    );
    assert!(!home.contains("href=\"/sign-up\""));
    // The one-field form is enough to join.
    let (status, _, page) = send(&invite, form("/waitlist", "email=dana%40example.com", None)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(page.contains("You're on the list.") && page.contains("dana@example.com"));
    let joined = sqlx::query_scalar!("SELECT email FROM waitlist_entries").fetch_all(&pool).await.unwrap();
    assert_eq!(joined, ["dana@example.com"]);

    let open = app(pool, false, false);
    let (_, _, home) = send(&open, get("/", None)).await;
    assert!(home.contains("href=\"/sign-up\"") && !home.contains("action=\"/waitlist\""));
    // Limits on the page are the ones the product enforces.
    for fact in ["3 hours", "13, 14, 15, 16, 17, 18", "320 MiB", "pg_trgm", "$9.99", "7-day free trial", "MIT"] {
        assert!(home.contains(fact), "{fact}");
    }
    assert_eq!((app::console::MAX_SANDBOXES, app::console::MAX_TEMPLATES, app::console::MAX_TTL), (3, 5, 10800));
    assert_eq!(app::console::VERSIONS, [13, 14, 15, 16, 17, 18]);
}
