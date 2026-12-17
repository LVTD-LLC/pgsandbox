#![cfg(feature = "auth")]
//! Cloudflare Turnstile on the email sign-up and sign-in forms, against a local siteverify double.
use pgsandbox as app;

use app_core::Config;
use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use tower::ServiceExt;

mod common;

const SITE_KEY: &str = "test-turnstile-site-key";
const SECRET: &str = "test-turnstile-secret";
const GOOD: &str = "good-token";

/// A siteverify endpoint that accepts only `GOOD` with `SECRET`, and counts calls.
async fn siteverify_double() -> (String, Arc<AtomicUsize>) {
    #[derive(serde::Deserialize)]
    struct Form {
        secret: String,
        response: String,
    }
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = Router::new().route(
        "/siteverify",
        axum::routing::post(move |axum::extract::Form(form): axum::extract::Form<Form>| {
            counter.fetch_add(1, Ordering::SeqCst);
            async move {
                let success = form.secret == SECRET && form.response == GOOD;
                axum::Json(serde_json::json!({ "success": success, "error-codes": [] }))
            }
        }),
    );
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (format!("http://{address}/siteverify"), calls)
}

/// The site with mail going to the local double and Turnstile verifying at `endpoint`.
fn site(pool: sqlx::PgPool, endpoint: String) -> Router {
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
    let config = app::turnstile::Config { site_key: SITE_KEY.into(), secret_key: SECRET.into() };
    Arc::get_mut(&mut state).unwrap().turnstile =
        Some(app::turnstile::Client::with_endpoint(config, endpoint).unwrap());
    let router = app::routes::router(state.clone());
    common::mail_app((state, router)).1
}

async fn post(site: &Router, path: &str, body: &str) -> axum::response::Response {
    site.clone()
        .oneshot(
            Request::post(path)
                .header(header::ORIGIN, "http://test.local")
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(body.to_owned()))
                .unwrap(),
        )
        .await
        .unwrap()
}

async fn get(site: &Router, path: &str) -> String {
    let response = site.clone().oneshot(Request::get(path).body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    String::from_utf8(response.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap()
}

async fn pending(pool: &sqlx::PgPool) -> Option<i64> {
    sqlx::query!("SELECT count(*) AS count FROM pending_signups").fetch_one(pool).await.unwrap().count
}

#[sqlx::test(migrations = "../migrations")]
async fn both_forms_render_the_widget_and_script(pool: sqlx::PgPool) {
    let (endpoint, _) = siteverify_double().await;
    let site = site(pool, endpoint);
    for path in ["/sign-up", "/sign-in"] {
        let page = get(&site, path).await;
        assert!(page.contains(&format!("data-sitekey=\"{SITE_KEY}\"")), "{path}");
        assert!(page.contains(app::turnstile::SCRIPT), "{path}");
        assert!(!page.contains(SECRET), "{path} must never render the secret");
    }
    // The privacy policy names Cloudflare only while Turnstile is on.
    assert!(get(&site, "/privacy").await.contains("<strong>Cloudflare</strong>"));
}

#[sqlx::test(migrations = "../migrations")]
async fn sign_up_sends_no_email_without_a_valid_token(pool: sqlx::PgPool) {
    let (endpoint, calls) = siteverify_double().await;
    let site = site(pool.clone(), endpoint);
    for body in [
        "email=bot%40example.com&password=correct-horse".to_string(),
        "email=bot%40example.com&password=correct-horse&cf-turnstile-response=forged".to_string(),
        format!("email=bot%40example.com&password=correct-horse&cf-turnstile-response={}", "x".repeat(2049)),
    ] {
        let response = post(&site, "/sign-up", &body).await;
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert!(!response.headers().contains_key(header::SET_COOKIE));
        let page = String::from_utf8(response.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
        assert!(page.contains("complete the security check"));
        assert!(page.contains("value=\"bot@example.com\""), "the form keeps the user's input");
    }
    // Empty and oversized tokens are refused without asking Cloudflare.
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(pending(&pool).await, Some(0));
    assert!(common::mails(&site, "bot@example.com").await.is_empty());

    let response = post(
        &site,
        "/sign-up",
        &format!("email=human%40example.com&password=correct-horse&cf-turnstile-response={GOOD}"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(common::mails(&site, "human@example.com").await.len(), 1);
}

#[sqlx::test(migrations = "../migrations")]
async fn sign_in_needs_a_valid_token_even_with_the_right_password(pool: sqlx::PgPool) {
    app_auth::users::sign_up(&pool, "member@example.com", "correct-horse".into()).await.unwrap();
    let (endpoint, _) = siteverify_double().await;
    let site = site(pool, endpoint);
    let refused =
        post(&site, "/sign-in", "email=member%40example.com&password=correct-horse&cf-turnstile-response=forged").await;
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert!(!refused.headers().contains_key(header::SET_COOKIE));

    let accepted = post(
        &site,
        "/sign-in",
        &format!("email=member%40example.com&password=correct-horse&cf-turnstile-response={GOOD}"),
    )
    .await;
    assert_eq!(accepted.status(), StatusCode::SEE_OTHER);
    let cookie = accepted.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.starts_with("session="));
}

#[sqlx::test(migrations = "../migrations")]
async fn an_unreachable_cloudflare_fails_closed(pool: sqlx::PgPool) {
    let site = site(pool.clone(), "http://127.0.0.1:1/siteverify".into());
    let response = post(
        &site,
        "/sign-up",
        &format!("email=human%40example.com&password=correct-horse&cf-turnstile-response={GOOD}"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(pending(&pool).await, Some(0));
}
