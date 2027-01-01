//! HTML templates (maud, compile-time checked). `layout` wraps every page.

pub mod attribution;
pub use attribution::GENERATOR;
#[cfg(feature = "auth")]
pub mod admin;
#[cfg(feature = "api")]
pub mod api_docs;
#[cfg(feature = "blog")]
pub mod blog;
pub mod company;
#[cfg(feature = "api")]
pub mod console;
#[cfg(feature = "docs")]
pub mod docs;
pub mod legal;
#[cfg(feature = "api")]
pub mod oauth_server;
pub mod pages;
#[cfg(feature = "auth")]
pub mod settings;
#[cfg(feature = "auth")]
pub mod two_factor;
#[cfg(feature = "auth")]
pub mod waitlist;

use crate::AppState;
use app_auth::User;
use maud::{DOCTYPE, Markup, PreEscaped, html};

pub const SITE_NAME: &str = "PGSandbox";
pub const HOME_TITLE: &str = "Throwaway Postgres databases for CI and coding agents";
/// Search and link-preview summary for pages that do not pass their own description.
pub const SITE_DESCRIPTION: &str = "PGSandbox gives each CI job or coding agent its own PostgreSQL database with your schema and seed data in it, then deletes it when the run ends.";
/// Alt text for `assets/og-image.png`; update both together (see app/og-image/).
pub const OG_IMAGE_ALT: &str = "PGSandbox: A throwaway Postgres for every test run. A database inside a countdown ring, with a bar showing its time running down.";

/// `08 Oct 2026`, for account and key listings.
pub fn short_date(t: time::OffsetDateTime) -> String {
    t.format(time::macros::format_description!("[day] [month repr:short] [year]")).unwrap_or_default()
}

pub struct Page<'a> {
    pub title: &'a str,
    /// Path (starting with `/`) used for the canonical URL; empty to omit.
    pub path: &'a str,
    pub user: Option<&'a User>,
    pub body: Markup,
}

pub fn layout(state: &AppState, page: Page<'_>) -> Markup {
    layout_with_metadata(state, page, None, None)
}

/// Pages may pass their own description (else `SITE_DESCRIPTION`); blog posts add article metadata.
pub fn layout_with_metadata(
    state: &AppState,
    page: Page<'_>,
    description: Option<&str>,
    article: Option<(&str, time::Date)>,
) -> Markup {
    let full_title = if page.path == "/" {
        format!("{SITE_NAME} — {}", page.title)
    } else {
        format!("{} — {SITE_NAME}", page.title)
    };
    let description = description
        .or_else(|| legal::PAGES.iter().chain(company::PAGES).find(|entry| entry.0 == page.path).map(|entry| entry.2))
        .unwrap_or(SITE_DESCRIPTION);
    let site_url = state.cfg.site_url.trim_end_matches('/');
    let (image, image_alt) = og_image(state, page.path);
    let structured_data = state.structured_data.get(page.path);
    html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                meta name="generator" content=(GENERATOR);
                title { (full_title) }
                meta name="robots" content=(if structured_data.is_some() { "index, follow, max-image-preview:large" } else { "noindex, follow" });
                @if let Some(data) = structured_data {
                    (data)
                }
                @if !page.path.is_empty() {
                    link rel="canonical" href={ (site_url) (page.path) };
                }
                meta name="description" content=(description);
                meta property="og:title" content=(full_title);
                meta property="og:description" content=(description);
                meta property="og:site_name" content=(SITE_NAME);
                @if !page.path.is_empty() {
                    meta property="og:url" content={ (site_url) (page.path) };
                }
                meta property="og:type" content=(if article.is_some() { "article" } else { "website" });
                // Public pages use generated cards; unregistered pages fall back to og-image.png.
                meta property="og:image" content={ (site_url) (image) };
                meta property="og:image:type" content="image/png";
                meta property="og:image:width" content="1200";
                meta property="og:image:height" content="630";
                meta property="og:image:alt" content=(image_alt);
                meta name="twitter:card" content="summary_large_image";
                meta name="twitter:title" content=(full_title);
                meta name="twitter:description" content=(description);
                meta name="twitter:image" content={ (site_url) (image) };
                meta name="twitter:image:alt" content=(image_alt);
                @if let Some((author, date)) = article {
                    meta name="author" content=(author);
                    meta property="article:published_time" content={ (date) "T00:00:00Z" };
                }
                @if cfg!(feature = "blog") {
                    link rel="alternate" type="application/rss+xml" title={ (SITE_NAME) " Blog" } href="/blog/rss.xml";
                }
                link rel="icon" href=(state.asset_url("favicon.svg")) type="image/svg+xml";
                link rel="icon" sizes="32x32" type="image/png" href=(state.asset_url("kit/icon-32.png"));
                link rel="apple-touch-icon" href=(state.asset_url("kit/icon-180.png"));
                link rel="preload" as="font" type="font/woff2" crossorigin href=(state.asset_url("fonts/schibsted-grotesk.woff2"));
                style { (PreEscaped(font_faces(state))) }
                link rel="stylesheet" href=(state.asset_url("style.css"));
                // Apply the saved theme before first paint to avoid a flash.
                script { (PreEscaped(THEME_BOOT)) }
                (analytics_script(state, page.user))
                (sentry_script(state))
            }
            body {
                @if app_shell(&page) {
                    div class="app" {
                        (sidebar(state, &page))
                        div class="app-main" {
                            main { (page.body) }
                            footer class="site-footer" {
                                div class="footer-inner" {
                                    span class="muted" { "© " (time::OffsetDateTime::now_utc().year()) " " (legal::COMPANY) ". " a href=(attribution::URL) { (attribution::CREDIT) } }
                                    nav aria-label="Footer" {
                                        a class="muted" href="/contact" { "Contact" }
                                        a class="muted" href="/terms" { "Terms" }
                                        a class="muted" href="/privacy" { "Privacy" }
                                        a class="muted" href="/healthz" { "Status" }
                                    }
                                }
                            }
                        }
                    }
                } @else {
                    (navbar(state, &page))
                    main class="container" { (page.body) }
                    (footer())
                }
                script { (PreEscaped(THEME_TOGGLE)) }
            }
        }
    }
}

/// The two typefaces, declared here so their URLs carry the asset hash.
fn font_faces(state: &AppState) -> String {
    format!(
        "@font-face{{font-family:\"Schibsted Grotesk\";src:url(\"{}\") format(\"woff2\");font-weight:400 900;font-display:swap}}\
         @font-face{{font-family:\"JetBrains Mono\";src:url(\"{}\") format(\"woff2\");font-weight:100 800;font-display:swap}}",
        state.asset_url("fonts/schibsted-grotesk.woff2"),
        state.asset_url("fonts/jetbrains-mono.woff2")
    )
}

/// Where a signed-out visitor is sent to get an account: the waitlist while
/// sign-up is by invitation, else the sign-up form.
pub fn join(state: &AppState) -> (&'static str, &'static str) {
    #[cfg(feature = "auth")]
    if state.waitlist.invite_only {
        return (crate::waitlist::PATH, "Join the waitlist");
    }
    let _ = state;
    ("/sign-up", "Get started")
}

/// Signed-in product pages get the sidebar; everything else the marketing frame.
fn app_shell(page: &Page<'_>) -> bool {
    page.user.is_some()
        && matches!(
            page.path,
            "/dashboard" | "/templates" | "/connect" | "/settings" | "/settings/two-factor" | "/admin" | "/billing"
        )
}

fn footer() -> Markup {
    html! {
        footer class="site-footer" {
            div class="container" {
                div class="footer-grid" {
                    div {
                        a class="brand" href="/" { (logo()) span { (SITE_NAME) } }
                        p { "Throwaway Postgres databases for CI and coding agents. Each one starts from your template and deletes itself. Open source." }
                    }
                    div {
                        h2 { "Product" }
                        nav aria-label="Product" {
                            a href="/#how" { "How it works" }
                            a href="/#uses" { "When to use it" }
                            a href="/#agents" { "For agents" }
                            a href="/#pricing" { "Pricing" }
                            a href="/#limits" { "Limits" }
                            @if cfg!(feature = "docs") { a href="/docs" { "Docs" } }
                            @if cfg!(feature = "api") { a href="/api/v1/docs" { "API reference" } }
                        }
                    }
                    div {
                        h2 { "Company" }
                        nav aria-label="Company" {
                            a href="/about" { "About" }
                            a href="/contact" { "Contact" }
                            a href="/media-kit" { "Media kit" }
                            @if cfg!(feature = "blog") {
                                a href="/blog" { "Blog" }
                                a href="/blog/rss.xml" { "RSS" }
                            }
                        }
                    }
                    div {
                        h2 { "Legal" }
                        nav aria-label="Legal" {
                            a href="/terms" { "Terms" }
                            a href="/privacy" { "Privacy" }
                            a href="/healthz" { "Status" }
                        }
                    }
                }
                div class="footer-inner" {
                    span class="muted" {
                        "© " (time::OffsetDateTime::now_utc().year()) " " (legal::COMPANY) ". "
                        // Optional attribution: remove this link if you prefer.
                        a href=(attribution::URL) { (attribution::CREDIT) }
                    }
                    (theme_choices())
                }
            }
        }
    }
}

fn side_link(page: &Page<'_>, href: &str, label: &str, icon: Markup) -> Markup {
    html! {
        a class="side-link" href=(href) aria-current=[(page.path == href).then_some("page")] { (icon) (label) }
    }
}

fn side_icon(path: &str) -> Markup {
    html! {
        svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" {
            (PreEscaped(path))
        }
    }
}

/// The signed-in frame: product navigation on the left, the account at its foot.
fn sidebar(state: &AppState, page: &Page<'_>) -> Markup {
    let is_admin = page.user.is_some_and(|user| user.is_admin);
    html! {
        aside class="app-side" {
            a class="brand" href="/dashboard" { (logo()) span { (SITE_NAME) } }
            nav class="primary-nav-list" aria-label="Main navigation" {
                (side_link(page, "/dashboard", "Databases", side_icon(r#"<ellipse cx="12" cy="6" rx="8" ry="3"/><path d="M4 6v6c0 1.7 3.6 3 8 3s8-1.3 8-3V6M4 12v6c0 1.7 3.6 3 8 3s8-1.3 8-3v-6"/>"#)))
                @if cfg!(feature = "api") {
                    (side_link(page, "/templates", "Templates", side_icon(r#"<path d="m12 3 9 5-9 5-9-5 9-5Z"/><path d="m3 13 9 5 9-5M3 17.5l9 5 9-5" opacity=".55"/>"#)))
                    (side_link(page, "/connect", "Connect", side_icon(r#"<path d="M9 7V3m6 4V3M7 7h10v5a5 5 0 0 1-10 0V7Zm5 10v4"/>"#)))
                }
            }
            p class="side-label" { "Account" }
            (side_link(page, "/settings", "Settings", side_icon(r#"<circle cx="12" cy="12" r="3"/><path d="M12 3v2m0 14v2M3 12h2m14 0h2M5.6 5.6 7 7m10 10 1.4 1.4M18.4 5.6 17 7M7 17l-1.4 1.4"/>"#)))
            @if cfg!(feature = "stripe") {
                (side_link(page, "/billing", "Billing", side_icon(r#"<rect x="3" y="5" width="18" height="14" rx="2"/><path d="M3 10h18"/>"#)))
            }
            @if is_admin {
                (side_link(page, "/admin", "Admin", side_icon(r#"<path d="M12 3 5 6v6c0 4 3 7 7 9 4-2 7-5 7-9V6l-7-3Z"/>"#)))
            }
            p class="side-label" { "Help" }
            @if cfg!(feature = "docs") {
                (side_link(page, "/docs", "Docs", side_icon(r#"<path d="M5 4h10a4 4 0 0 1 4 4v12H9a4 4 0 0 1-4-4V4Zm0 12a4 4 0 0 1 4-4h10"/>"#)))
            }
            (side_link(page, "/contact", "Contact", side_icon(r#"<rect x="3" y="5" width="18" height="14" rx="2"/><path d="m3 7 9 6 9-6"/>"#)))
            div class="side-foot" { (account_actions(state, page)) }
        }
    }
}

/// The page's generated card when it has one, else the static default image.
fn og_image<'a>(state: &'a AppState, path: &str) -> (String, &'a str) {
    if let Some(card) = state.og.image(path) {
        return card;
    }
    (state.asset_url("og-image.png"), OG_IMAGE_ALT)
}

const THEME_BOOT: &str = r#"(function(){var t;try{t=localStorage.getItem('theme')}catch(e){}if(t==='dark'||(t!=='light'&&matchMedia('(prefers-color-scheme: dark)').matches))document.documentElement.dataset.theme='dark';})();"#;

const THEME_TOGGLE: &str = r#"(function(){
var media=matchMedia('(prefers-color-scheme: dark)'),preference='system';
try{var saved=localStorage.getItem('theme');if(saved==='light'||saved==='dark')preference=saved}catch(e){}
function apply(){document.documentElement.dataset.theme=preference==='system'?(media.matches?'dark':'light'):preference;document.querySelectorAll('[data-theme-value]').forEach(function(button){button.setAttribute('aria-pressed',String(button.dataset.themeValue===preference))})}
function choose(value){preference=value;try{if(value==='system')localStorage.removeItem('theme');else localStorage.setItem('theme',value)}catch(e){}apply()}
document.querySelectorAll('[data-theme-value]').forEach(function(button){button.addEventListener('click',function(){choose(button.dataset.themeValue)})});
media.addEventListener('change',apply);apply();
document.addEventListener('keydown',function(e){if(e.key==='Escape')document.querySelectorAll('.account-menu[open]').forEach(function(menu){menu.removeAttribute('open');menu.querySelector('summary').focus()})});
document.addEventListener('click',function(e){document.querySelectorAll('.account-menu[open]').forEach(function(menu){if(!menu.contains(e.target))menu.removeAttribute('open')})});
})();"#;

pub fn theme_choices() -> Markup {
    html! {
        div class="theme-choices" role="group" aria-label="Color theme" {
            button type="button" data-theme-value="light" aria-pressed="false" { (sun_icon()) "Light" }
            button type="button" data-theme-value="dark" aria-pressed="false" { (moon_icon()) "Dark" }
            button type="button" data-theme-value="system" aria-pressed="true" {
                svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" aria-hidden="true" {
                    rect x="3" y="4" width="18" height="12" rx="2" {} path d="M8 20h8m-4-4v4" {}
                }
                "System"
            }
        }
    }
}

/// The uploaded picture when there is one, else the email's first letter.
#[cfg(feature = "auth")]
fn account_avatar(state: &AppState, user: &User) -> Markup {
    #[cfg(feature = "storage")]
    if let Some(key) = &user.avatar_key {
        return html! {
            img class="account-avatar" src=(crate::avatars::url(&state.storage, key)) alt="" width="30" height="30";
        };
    }
    let _ = state;
    html! { span class="account-avatar" aria-hidden="true" { (settings::initial(user)) } }
}

fn navbar(state: &AppState, page: &Page<'_>) -> Markup {
    html! {
        header class=(if page.user.is_some() { "site-header nav-account" } else { "site-header" }) {
            div class="container header-inner" {
                a class="brand" href="/" { (logo()) span { (SITE_NAME) } }
                nav class="primary-nav" aria-label="Main navigation" {
                    @if page.user.is_some() {
                        a class="nav-item" href="/dashboard" { "Dashboard" }
                    }
                }
                div class="header-actions" {
                    nav class="resource-nav" aria-label="Resources" {
                        a class="nav-link" href="/#how" { "How it works" }
                        a class="nav-link" href="/#pricing" { "Pricing" }
                        @if cfg!(feature = "docs") { a class="nav-link" href="/docs" aria-current=[page.path.starts_with("/docs").then_some("true")] { "Docs" } }
                        @if cfg!(feature = "blog") { a class="nav-link" href="/blog" aria-current=[page.path.starts_with("/blog").then_some("true")] { "Blog" } }
                    }
                    (account_actions(state, page))
                }
            }
        }
    }
}

/// The account menu when signed in, else sign-in and sign-up buttons.
#[cfg(feature = "auth")]
fn account_actions(state: &AppState, page: &Page<'_>) -> Markup {
    html! {
        @match page.user {
            Some(user) => {
                details class="account-menu" {
                    summary aria-label="Account menu" {
                        (account_avatar(state, user))
                        span class="account-email" aria-hidden="true" { (user.email) }
                        svg class="account-chevron" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true" { path d="m4 6 4 4 4-4" {} }
                    }
                    div class="account-dropdown" {
                        div class="account-identity" { span { "Signed in as" } strong { (user.email) } }
                        @if user.is_admin {
                            a href="/admin" aria-current=[(page.path == "/admin").then_some("page")] { "Admin panel" }
                        }
                        a href="/settings" aria-current=[(page.path == "/settings").then_some("page")] { "Account settings" }
                        form method="post" action="/sign-out" { button type="submit" { "Sign out" } }
                    }
                }
            }
            None => {
                a class="btn" href="/sign-in" { "Sign in" }
                a class="btn btn-primary" href=(join(state).0) { (join(state).1) }
            }
        }
    }
}

/// Without accounts there is nobody to sign in.
#[cfg(not(feature = "auth"))]
fn account_actions(_: &AppState, _: &Page<'_>) -> Markup {
    html! {}
}

/// The mark beside the product name: `assets/logo.svg`, inlined so `currentColor`
/// follows the accent in both themes. Replace that file to change the logo.
pub fn logo() -> Markup {
    html! { span class="brand-icon" aria-hidden="true" { (PreEscaped(include_str!("../../assets/logo.svg"))) } }
}
pub fn sun_icon() -> Markup {
    html! { svg class="icon icon-sun" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true" { circle cx="12" cy="12" r="4" {} path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4" {} } }
}
pub fn moon_icon() -> Markup {
    html! { svg class="icon icon-moon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" { path d="M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8z" {} } }
}

fn analytics_script(state: &AppState, user: Option<&User>) -> Markup {
    #[cfg(feature = "posthog-web")]
    if let Some(config) = &state.analytics {
        return html! {
            script defer src=(state.asset_url("analytics.js"))
                data-project-token=(config.project_token)
                data-api-host=(config.api_host) data-sdk-url=(config.sdk_url)
                data-web-analytics=(cfg!(feature = "posthog-web"))
                data-user-id=(user.map(|user| user.id.to_string()).unwrap_or_default()) {}
        };
    }
    let _ = (state, user);
    html! {}
}

fn sentry_script(state: &AppState) -> Markup {
    #[cfg(feature = "sentry")]
    if let Some(sentry) = &state.sentry {
        return html! {
            @for (name, value) in crate::sentry::trace_headers() {
                meta name=(name) content=(value);
            }
            script defer src=(state.asset_url("sentry.js"))
                data-errors=(cfg!(feature = "sentry-errors"))
                data-traces=(cfg!(feature = "sentry-traces"))
                data-logs=(cfg!(feature = "sentry-logs"))
                data-metrics=(cfg!(feature = "sentry-metrics"))
                data-replay=(cfg!(feature = "sentry-replay"))
                data-dsn=(sentry.dsn)
                data-environment=(sentry.environment)
                data-release=(crate::sentry::release())
                data-traces-rate=(sentry.traces_sample_rate)
                data-replay-rate=(sentry.replay_sample_rate)
                data-profile-rate=(sentry.profile_sample_rate) {}
        };
    }
    let _ = state;
    html! {}
}
