//! The waitlist end to end: joining stores one entry and tells the owner by
//! email and through Apprise; sign-up by invitation is closed until an admin
//! sends an invitation, and the invitation fixes the account's email.
#![cfg(feature = "auth")]
mod common;

use pgsandbox as app;

use app_core::Config;
use app_core::jobs::{self, Role};
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use sqlx::PgPool;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tower::ServiceExt;

const OWNER: &str = "owner@example.com";

/// A stand-in for the Apprise API: records each notification and the
/// Authorization header it arrived with.
type Notices = Arc<Mutex<Vec<(String, String, String)>>>;

#[derive(serde::Deserialize)]
struct Notice {
    title: String,
    body: String,
}

fn apprise_double() -> (String, Notices) {
    let notices = Notices::default();
    let recorded = notices.clone();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let listener = tokio::net::TcpListener::from_std(listener).unwrap();
    tokio::spawn(async move {
        let router = Router::new()
            .route(
                "/notify/pgsandbox",
                axum::routing::post(
                    |axum::extract::State(notices): axum::extract::State<Notices>,
                     headers: axum::http::HeaderMap,
                     axum::extract::Form(notice): axum::extract::Form<Notice>| async move {
                        let auth = headers
                            .get(header::AUTHORIZATION)
                            .and_then(|value| value.to_str().ok())
                            .unwrap_or_default()
                            .to_owned();
                        notices.lock().unwrap().push((auth, notice.title, notice.body));
                        StatusCode::OK
                    },
                ),
            )
            .with_state(recorded);
        axum::serve(listener, router).await.unwrap();
    });
    (format!("http://bot:s3cret@{address}/notify/pgsandbox"), notices)
}

fn app(pool: PgPool, invite_only: bool, apprise: Option<&str>) -> (app::SharedState, Router) {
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
    Arc::get_mut(&mut state).unwrap().waitlist = app::waitlist::Config {
        invite_only,
        notify_email: Some(OWNER.into()),
        apprise: apprise.map(|url| app::waitlist::Apprise::new(url).unwrap()),
    };
    common::mail_app((state, Router::new()))
}

async fn send(router: &Router, request: Request<Body>) -> (StatusCode, axum::http::HeaderMap, String) {
    let response = router.clone().oneshot(request).await.unwrap();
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

fn cookie(headers: &axum::http::HeaderMap) -> String {
    headers[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_owned()
}

async fn run_jobs(pool: &PgPool, state: &app::SharedState, done: i64) {
    let (shutdown, rx) = tokio::sync::watch::channel(false);
    let config = jobs::Config {
        role: Role::Both,
        concurrency: 1,
        poll: Duration::from_millis(50),
        shutdown: Duration::from_secs(5),
        lease: Duration::from_secs(60),
    };
    let worker = jobs::Worker::new(pool.clone(), state.clone(), app::jobs::registry(), config);
    let handle = tokio::spawn(worker.run(rx));
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let finished = sqlx::query_scalar!(r#"SELECT count(*) AS "count!" FROM jobs WHERE state = 'done'"#)
                .fetch_one(pool)
                .await
                .unwrap();
            if finished >= done {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("jobs complete");
    shutdown.send(true).unwrap();
    handle.await.unwrap();
}

/// A signed-in admin: created directly, then signed in through the form.
async fn admin(pool: &PgPool, app: &Router) -> String {
    app_auth::users::sign_up(pool, "admin@example.com", "correct-horse".into()).await.unwrap();
    app::admin::set_admin(pool, "admin@example.com", true).await.unwrap();
    let (status, headers, _) =
        send(app, form("/sign-in", "email=admin%40example.com&password=correct-horse", None)).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    cookie(&headers)
}

#[sqlx::test(migrations = "../migrations")]
async fn joining_stores_one_entry_and_notifies_the_owner_twice_over(pool: PgPool) {
    let (url, notices) = apprise_double();
    let (state, app) = app(pool.clone(), true, Some(&url));

    let (status, _, page) = send(&app, get("/waitlist", None)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(page.contains("action=\"/waitlist\"") && page.contains("name=\"use_case\""));
    assert!(page.contains("index, follow"), "the waitlist is a public page");
    let event = "data-analytics-event=\"waitlist joined\"";
    assert!(!page.contains(event), "opening the form is not a request");
    let (_, _, privacy) = send(&app, get("/privacy", None)).await;
    assert!(privacy.contains("alert service"), "the privacy policy names who receives the request");

    let body = "email=Dana%40Example.com&use_case=CI+for+%3Cb%3ERails%3C%2Fb%3E";
    let (status, _, page) = send(&app, form("/waitlist", body, None)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(page.contains("dana@example.com"), "the confirmation names the normalised address");
    assert!(page.contains(event), "a signed-out request is measured");

    // Joining again changes nothing and queues nothing, with the same answer.
    let (status, _, again) = send(&app, form("/waitlist", "email=dana%40example.com", None)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(again.contains("dana@example.com"));
    assert_eq!(again, page, "a repeat request must not reveal that the address was listed");
    let entries = sqlx::query!("SELECT email, use_case FROM waitlist_entries").fetch_all(&pool).await.unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].use_case, "CI for <b>Rails</b>");
    let kinds = sqlx::query_scalar!("SELECT kind FROM jobs ORDER BY kind").fetch_all(&pool).await.unwrap();
    assert_eq!(kinds, ["notify_waitlist_apprise", "notify_waitlist_email"]);

    // Nothing is emailed to an address nobody has verified.
    assert!(common::mails(&app, "dana@example.com").await.is_empty());

    run_jobs(&pool, &state, 2).await;
    let mails = common::mails(&app, OWNER).await;
    assert_eq!(mails.len(), 1);
    assert_eq!(mails[0].0, "PGSandbox waitlist: dana@example.com");
    assert!(mails[0].1.contains("CI for <b>Rails</b>") && mails[0].1.contains("http://test.local/admin#waitlist"));
    assert_eq!(common::reply_to(&app, OWNER).await.as_deref(), Some("dana@example.com"));

    let notices = notices.lock().unwrap();
    assert_eq!(notices.len(), 1);
    // bot:s3cret, sent as a header and never in the request line.
    assert_eq!(notices[0].0, "Basic Ym90OnMzY3JldA==");
    assert_eq!(notices[0].1, "PGSandbox waitlist: dana@example.com");
    assert!(notices[0].2.contains("CI for <b>Rails</b>"));
}

#[sqlx::test(migrations = "../migrations")]
async fn invalid_requests_are_refused_with_the_input_kept(pool: PgPool) {
    let (_state, app) = app(pool.clone(), true, None);
    let (status, _, page) = send(&app, form("/waitlist", "email=nope&use_case=agents", None)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        page.contains("Enter a valid email address.") && page.contains("value=\"nope\"") && page.contains("agents")
    );
    assert!(!page.contains("data-analytics-event"), "a refused request is not measured");
    let long = "x".repeat(app::waitlist::USE_CASE_MAX + 1);
    let (status, _, _) = send(&app, form("/waitlist", &format!("email=a%40example.com&use_case={long}"), None)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let count = sqlx::query_scalar!(r#"SELECT count(*) AS "count!" FROM waitlist_entries"#).fetch_one(&pool).await;
    assert_eq!(count.unwrap(), 0);
    // A cross-site form post never reaches the handler.
    let foreign = Request::post("/waitlist")
        .header(header::ORIGIN, "https://evil.example")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from("email=a%40example.com"))
        .unwrap();
    assert_eq!(send(&app, foreign).await.0, StatusCode::FORBIDDEN);
}

#[sqlx::test(migrations = "../migrations")]
async fn sign_up_is_closed_without_an_invitation(pool: PgPool) {
    let (_state, app) = app(pool.clone(), true, None);
    let (_, _, home) = send(&app, get("/", None)).await;
    assert!(home.contains("href=\"/waitlist\"") && !home.contains("href=\"/sign-up\""));

    for path in ["/sign-up", "/sign-up?invite=", "/sign-up?invite=zz", &format!("/sign-up?invite={}", "a".repeat(64))] {
        let (status, headers, _) = send(&app, get(path, None)).await;
        assert_eq!(status, StatusCode::SEE_OTHER, "{path}");
        assert_eq!(headers[header::LOCATION], "/waitlist", "{path}");
    }
    let guess = format!("invite={}", "b".repeat(64));
    for cookie in [None, Some(guess.as_str())] {
        assert_eq!(send(&app, get("/sign-up", cookie)).await.1[header::LOCATION], "/waitlist");
        let body = format!("email=eve%40example.com&password=correct-horse&{guess}");
        let (status, headers, _) = send(&app, form("/sign-up", &body, cookie)).await;
        assert_eq!(status, StatusCode::SEE_OTHER);
        assert_eq!(headers[header::LOCATION], "/waitlist");
    }
    assert!(common::mails(&app, "eve@example.com").await.is_empty(), "no verification code is sent");
    let users = sqlx::query_scalar!(r#"SELECT count(*) AS "count!" FROM users"#).fetch_one(&pool).await.unwrap();
    assert_eq!(users, 0);
}

#[sqlx::test(migrations = "../migrations")]
async fn an_admin_invitation_opens_sign_up_for_that_address_only(pool: PgPool) {
    let (_state, app) = app(pool.clone(), true, None);
    send(&app, form("/waitlist", "email=dana%40example.com&use_case=agent+tests", None)).await;
    let entry = sqlx::query_scalar!("SELECT id FROM waitlist_entries").fetch_one(&pool).await.unwrap();
    let invite_path = format!("/admin/waitlist/{entry}/invite");

    // Only an admin can invite.
    assert_eq!(send(&app, form(&invite_path, "", None)).await.0, StatusCode::SEE_OTHER);
    app_auth::users::sign_up(&pool, "user@example.com", "correct-horse".into()).await.unwrap();
    let (_, headers, _) = send(&app, form("/sign-in", "email=user%40example.com&password=correct-horse", None)).await;
    assert_eq!(send(&app, form(&invite_path, "", Some(&cookie(&headers)))).await.0, StatusCode::FORBIDDEN);
    assert!(common::mails(&app, "dana@example.com").await.is_empty());

    let admin = admin(&pool, &app).await;
    let (_, _, page) = send(&app, get("/admin", Some(&admin))).await;
    assert!(page.contains("dana@example.com") && page.contains("agent tests") && page.contains("Waiting"));
    assert!(page.contains(&format!("action=\"{invite_path}\"")));

    let (status, headers, _) = send(&app, form(&invite_path, "", Some(&admin))).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers[header::LOCATION], "/admin?invite=sent#waitlist");
    let mails = common::mails(&app, "dana@example.com").await;
    assert_eq!(mails.len(), 1);
    assert_eq!(mails[0].0, "Your PGSandbox invitation");
    assert_eq!(common::reply_to(&app, "dana@example.com").await.as_deref(), Some(OWNER));
    let link = mails[0].1.lines().find(|line| line.starts_with("http://test.local/sign-up?invite=")).unwrap();
    let token = link.rsplit('=').next().unwrap();
    assert_eq!(token.len(), 64);
    // Only the hash of the token is stored.
    let stored = sqlx::query_scalar!("SELECT invite_hash FROM waitlist_entries").fetch_one(&pool).await.unwrap();
    assert!(!hex::encode(stored.unwrap()).contains(token));
    let (_, _, page) = send(&app, get("/admin?invite=sent", Some(&admin))).await;
    assert!(page.contains("Invitation sent.") && page.contains("Invite again"));

    // The link is exchanged for a cookie so the token leaves the address bar.
    let (status, headers, _) = send(&app, get(&format!("/sign-up?invite={token}"), None)).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers[header::LOCATION], "/sign-up");
    let raw = headers[header::SET_COOKIE].to_str().unwrap();
    assert!(raw.contains("HttpOnly") && raw.contains("SameSite=Lax") && raw.contains("Path=/sign-up"), "{raw}");
    let invite = cookie(&headers);
    let (status, headers, page) = send(&app, get("/sign-up", Some(&invite))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["x-robots-tag"], "noindex, nofollow");
    assert!(page.contains("value=\"dana@example.com\"") && page.contains("readonly"));
    assert!(!page.contains(token), "the token is never written into the page");

    // Posting another address still creates the invited account.
    let body = "email=mallory%40example.com&password=correct-horse";
    let (status, headers, _) = send(&app, form("/sign-up", body, Some(&invite))).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers[header::LOCATION], "/verify-email");
    assert!(common::mails(&app, "mallory@example.com").await.is_empty());
    let verified = common::complete(&app, &cookie(&headers), "dana@example.com").await;
    assert_eq!(verified.status(), StatusCode::SEE_OTHER);
    // Used once: the same invitation cannot start a second sign-up.
    assert_eq!(send(&app, get("/sign-up", Some(&invite))).await.1[header::LOCATION], "/waitlist");
    let emails = sqlx::query_scalar!("SELECT email FROM users ORDER BY email").fetch_all(&pool).await.unwrap();
    assert_eq!(emails, ["admin@example.com", "dana@example.com", "user@example.com"]);
    let (_, _, page) = send(&app, get("/admin", Some(&admin))).await;
    assert!(page.contains("Joined") && !page.contains(&format!("action=\"{invite_path}\"")));

    // A second invitation replaces the first link.
    send(&app, form("/waitlist", "email=erin%40example.com", None)).await;
    let erin = sqlx::query_scalar!("SELECT id FROM waitlist_entries WHERE email = 'erin@example.com'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let mut tokens = Vec::new();
    for _ in 0..2 {
        send(&app, form(&format!("/admin/waitlist/{erin}/invite"), "", Some(&admin))).await;
        let mails = common::mails(&app, "erin@example.com").await;
        tokens.push(mails.last().unwrap().1.split("invite=").nth(1).unwrap().lines().next().unwrap().to_owned());
    }
    assert_ne!(tokens[0], tokens[1]);
    assert_eq!(send(&app, get(&format!("/sign-up?invite={}", tokens[0]), None)).await.1[header::LOCATION], "/waitlist");
    assert_eq!(send(&app, get(&format!("/sign-up?invite={}", tokens[1]), None)).await.1[header::LOCATION], "/sign-up");
    let missing = format!("/admin/waitlist/{}/invite", uuid::Uuid::nil());
    assert_eq!(send(&app, form(&missing, "", Some(&admin))).await.0, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = "../migrations")]
async fn open_sign_up_keeps_working_and_ignores_invitations(pool: PgPool) {
    let (_state, app) = app(pool, false, None);
    let (_, _, home) = send(&app, get("/", None)).await;
    assert!(home.contains("href=\"/sign-up\""));
    assert_eq!(send(&app, get("/sign-up", None)).await.0, StatusCode::OK);
    let (status, headers, _) =
        send(&app, form("/sign-up", "email=ann%40example.com&password=correct-horse", None)).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers[header::LOCATION], "/verify-email");
}
