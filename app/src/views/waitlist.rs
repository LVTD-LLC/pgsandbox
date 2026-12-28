//! The waitlist form and its confirmation.
use crate::waitlist::{PATH, USE_CASE_MAX};
use maud::{Markup, html};

pub const TITLE: &str = "Join the waitlist";
pub const DESCRIPTION: &str = "Ask for access to PGSandbox. We add accounts a few at a time during the beta and reply to every request personally.";

/// `turnstile` is the Cloudflare Turnstile site key; `None` renders no widget.
pub fn form(email: &str, use_case: &str, error: Option<&str>, turnstile: Option<&str>) -> Markup {
    html! {
        section class="wait" {
            div {
                h1 { "Ask for access to PGSandbox." }
                p class="lede" { "Throwaway Postgres databases for CI and coding agents. We have limited capacity right now, so we are adding accounts a few at a time. 7-day free trial, then $9.99 a month." }
                ol class="wait-steps" {
                    li { div { b { "You ask" } " " span { "Leave your email and, if you like, a line about what you would run against it." } } }
                    li { div { b { "A person replies" } " " span { "Someone here reads your request and writes back from an address you can reply to." } } }
                    li { div { b { "You get an invitation" } " " span { "A private link creates your account. From there you can start a database in the dashboard, from CI or from your agent." } } }
                }
            }
            div class="auth-card" {
                header class="auth-head" {
                    h2 { "Request access" }
                }
                @if let Some(error) = error { p class="alert" role="alert" { (error) } }
                form class="form auth-form" method="post" action=(PATH) {
                    label { "Work email"
                        input type="email" name="email" value=(email) required autocomplete="email" autofocus placeholder="you@company.com";
                    }
                    label { "What would you use it for?"
                        textarea name="use_case" rows="4" maxlength=(USE_CASE_MAX) placeholder="CI for a Rails app, a coding agent that writes migrations, …" { (use_case) }
                        span class="hint" { "Optional. It helps us set the right limits for you." }
                    }
                    @if let Some(site_key) = turnstile {
                        div class="bot-check" data-sitekey=(site_key) data-action="waitlist" {}
                    }
                    button class="btn btn-primary btn-block" type="submit" { "Request access" }
                }
                p class="muted small auth-switch" { "Already invited? " a href="/sign-in" { "Sign in" } }
            }
        }
    }
}

/// Shown after the entry is stored. `analytics.js` reports the named event under
/// the visitor's anonymous id; it is the same for repeat requests, so the page
/// never reveals whether an address was already listed.
pub fn joined(email: &str) -> Markup {
    html! {
        section class="page auth-page" data-analytics-event="waitlist joined" {
            div class="auth-card" {
                header class="auth-head" {
                    h1 { "You're on the list." }
                    p class="muted" { "We saved " strong { (email) } ". A person reads every request and replies from a real inbox. Your invitation will arrive at this address." }
                }
                div class="form" {
                    a class="btn btn-block" href="/docs" { "Read the docs while you wait" }
                    a class="btn btn-block" href="/#how" { "See how it works" }
                }
            }
        }
    }
}
