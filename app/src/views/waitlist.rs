//! The waitlist form and its confirmation.
use crate::waitlist::{PATH, USE_CASE_MAX};
use maud::{Markup, html};

pub const TITLE: &str = "Join the waitlist";
pub const DESCRIPTION: &str =
    "Ask for access to PGSandbox. We are onboarding teams one at a time and reply to every request personally.";

/// `turnstile` is the Cloudflare Turnstile site key; `None` renders no widget.
pub fn form(email: &str, use_case: &str, error: Option<&str>, turnstile: Option<&str>) -> Markup {
    html! {
        section class="page auth-page" {
            div class="auth-card" {
                header class="auth-head" {
                    h1 { (TITLE) }
                    p class="muted" { "We are onboarding people one at a time. Leave your email and a person will write back." }
                }
                @if let Some(error) = error { p class="alert" role="alert" { (error) } }
                form class="form auth-form" method="post" action=(PATH) {
                    label { "Work email"
                        input type="email" name="email" value=(email) required autocomplete="email" autofocus placeholder="you@company.com";
                    }
                    label { "What would you use it for?"
                        textarea name="use_case" rows="4" maxlength=(USE_CASE_MAX) placeholder="CI for a Rails app, a coding agent that runs migrations, …" { (use_case) }
                        span class="hint" { "Optional. It helps us set you up with the right limits." }
                    }
                    @if let Some(site_key) = turnstile {
                        div class="cf-turnstile" data-sitekey=(site_key) data-action="waitlist" data-theme="auto" data-size="flexible" {}
                    }
                    button class="btn btn-primary btn-block" type="submit" { "Request access" }
                }
            }
            p class="muted small auth-switch" { "Already invited? " a href="/sign-in" { "Sign in" } }
        }
    }
}

pub fn joined(email: &str) -> Markup {
    html! {
        section class="page auth-page" {
            div class="auth-card" {
                header class="auth-head" {
                    h1 { "You're on the list" }
                    p class="muted" { "We saved " strong { (email) } ". A person reads every request and replies from a real inbox, usually within a couple of days." }
                }
                a class="btn btn-block" href="/docs" { "Read the docs while you wait" }
            }
        }
    }
}
