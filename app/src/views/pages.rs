#[cfg(all(feature = "auth", not(feature = "api")))]
use app_auth::User;
use maud::{Markup, html};
#[cfg(all(feature = "auth", not(feature = "api")))]
use time::macros::format_description;

/// What the landing page asks a visitor to do.
pub enum Join<'a> {
    /// Sign-up is by invitation: an inline form that posts an email to the
    /// waitlist. `turnstile` is the site key when the bot check is on.
    Waitlist { turnstile: Option<&'a str> },
    /// Sign-up is open: a button to the form.
    SignUp,
    /// No accounts in this build: an email link.
    Contact,
}

/// One line of a terminal figure: who is speaking, then the text.
fn line(who: &str, text: &str) -> Markup {
    html! { p { span class="who" { (format!("{who:<7}")) } (text) } }
}
fn reply(class: &str, text: &str) -> Markup {
    html! { p class=(class) { "       " (text) } }
}

fn join_form(join: &Join<'_>, label: &str) -> Markup {
    html! {
        @match join {
            Join::Waitlist { turnstile } => {
                form class="join" method="post" action="/waitlist" {
                    div class="join-row" {
                        label class="visually-hidden" for={ "email-" (label) } { "Work email" }
                        input id={ "email-" (label) } type="email" name="email" required autocomplete="email" placeholder="you@company.com";
                        button class="btn btn-primary" type="submit" { "Request access" }
                    }
                    @if let Some(site_key) = turnstile {
                        // Shown only when Cloudflare wants a person to interact.
                        div class="cf-turnstile" data-sitekey=(site_key) data-action="waitlist" data-theme="auto" data-appearance="interaction-only" {}
                    }
                    p class="join-note" { "Private beta. We add accounts a few at a time and reply to every request from a real inbox." }
                }
            }
            Join::SignUp => {
                div class="cta" { a class="btn btn-primary btn-lg arrow" href="/sign-up" { "Create an account" } }
            }
            Join::Contact => { div class="cta" { (contact_button()) } }
        }
    }
}

pub fn home(join: &Join<'_>) -> Markup {
    html! {
        section class="hero" {
            div {
                p class="eyebrow" { "Temporary Postgres for coding agents and CI" }
                h1 { "Give every agent run " em { "its own Postgres." } }
                p class="lede" {
                    "PGSandbox starts a temporary PostgreSQL database from your schema and seed data, hands it to one test run or coding agent, and deletes it within three hours. "
                    strong { "Nothing the agent does touches a database you care about." }
                }
                (join_form(join, "hero"))
            }
            figure class="fig" aria-label="An agent builds a template, starts a database, runs tests and deletes the database" {
                div class="fig-bar" { span { "fig. 1 — one agent run" } b { "postgres 17" } }
                div class="fig-body" {
                    (line("agent", "build_template  orders-v3"))
                    (reply("ok", "✓ snapshot saved from schema.sql + seed.sql"))
                    (line("agent", "create_sandbox  template=orders-v3 ttl=600"))
                    (reply("ok", "✓ database 7f3a9c2e · expires in 10:00"))
                    (line("agent", "npm test"))
                    (reply("dim", "  212 passed, 0 failed"))
                    (line("agent", "delete_sandbox  7f3a9c2e"))
                    (reply("ok", "✓ deleted · slot freed"))
                    div class="fig-rule" {}
                    div class="ttl" {
                        span { "lifetime" }
                        span class="ttl-track" { span class="ttl-fill live" {} }
                        span class="warn" { "deletes itself" }
                    }
                }
            }
        }
        dl class="facts" aria-label="Facts about the service" {
            div { dt { "3 h" } dd { "longest any database can live before it is deleted" } }
            div { dt { "16–18" } dd { "PostgreSQL major versions, with six common extensions" } }
            div { dt { "0" } dd { "public database ports: connections travel inside HTTPS" } }
            div { dt { "14" } dd { "MCP tools, each one matching a JSON API endpoint" } }
        }
        section class="section" {
            div class="section-head" {
                h2 { "A shared test database remembers everything." }
                p { "Yesterday's rows make today's test pass. A migration an agent tried overnight is still half applied. And the password in its environment keeps working long after the task is done." }
            }
            ul class="pains" {
                li {
                    p class="tag" { "Leftover state" }
                    h3 { "Tests that pass for the wrong reason" }
                    p { "A run inherits rows, sequences and locks from whoever used the database before it." }
                }
                li {
                    p class="tag" { "Blast radius" }
                    h3 { "One DROP from everyone's afternoon" }
                    p { "An agent exploring a fix runs destructive SQL against the database the whole team shares." }
                }
                li {
                    p class="tag" { "Credentials" }
                    h3 { "Long-lived passwords in agent context" }
                    p { "A connection string pasted into a prompt or an env file outlives the task it was meant for." }
                }
            }
        }
        section class="section" id="how" {
            div class="section-head" {
                h2 { "From your schema to a clean database in three calls." }
                p { "Use the JSON API from CI, the MCP server from an agent, or the dashboard by hand. All three run the same operations." }
            }
            div class="steps" {
                div class="step" {
                    div class="step-copy" {
                        p class="n" { "01" }
                        h3 { "Build a template" }
                        p { "Send your migrations and synthetic seed data as plain SQL. PGSandbox runs it once in an empty PostgreSQL 16, 17 or 18 and keeps the result as a named snapshot." }
                    }
                    div class="step-fig" {
                        figure class="fig fig-light" {
                            div class="fig-bar" { span { "POST /api/v1/templates" } b { "200" } }
                            div class="fig-body" {
                                p { "{ " span class="who" { "\"name\"" } ": \"orders-v3\"," }
                                p { "  " span class="who" { "\"version\"" } ": 17," }
                                p { "  " span class="who" { "\"extensions\"" } ": [\"pgcrypto\"]," }
                                p { "  " span class="who" { "\"sql\"" } ": \"create table orders (…\" }" }
                                div class="fig-rule" {}
                                p class="ok" { "✓ { \"name\": \"orders-v3\", \"version\": 17 }" }
                            }
                        }
                    }
                }
                div class="step" {
                    div class="step-copy" {
                        p class="n" { "02" }
                        h3 { "Start a copy for each run" }
                        p { "Every test job or agent task gets its own database, copied from the snapshot, with its own password and a lifetime you choose: anything from one second to three hours." }
                    }
                    div class="step-fig" {
                        figure class="fig fig-light" {
                            div class="fig-bar" { span { "create_sandbox" } b { "MCP" } }
                            div class="fig-body" {
                                p { span class="dim" { "template     " } "orders-v3" }
                                p { span class="dim" { "ttl_seconds  " } "600" }
                                div class="fig-rule" {}
                                p { span class="dim" { "id           " } "7f3a9c2e-…" }
                                p { span class="dim" { "user         " } "tester" }
                                p { span class="dim" { "password     " } span class="warn" { "shown once" } }
                                p { span class="dim" { "expires_at   " } "in 10:00" }
                            }
                        }
                    }
                }
                div class="step" {
                    div class="step-copy" {
                        p class="n" { "03" }
                        h3 { "Let it expire" }
                        p { "When the timer ends, the database and its storage are deleted. Delete it earlier to free the slot as soon as a run finishes. Templates stay until you remove them." }
                    }
                    div class="step-fig" {
                        figure class="fig fig-light" {
                            div class="fig-bar" { span { "Databases" } b { "2 of 3 running" } }
                            div class="fig-body" {
                                p { "7f3a9c2e  " span class="dim" { "pg 17" } }
                                div class="ttl" { span { "06:12" } progress class="life-bar" value="62" max="100" { "62%" } span { "left" } }
                                div class="fig-rule" {}
                                p { "c41d08aa  " span class="dim" { "pg 16" } }
                                div class="ttl" { span { "00:48" } progress class="life-bar" value="9" max="100" { "9%" } span { "left" } }
                            }
                        }
                    }
                }
            }
        }
        section class="section" id="agents" {
            div class="split" {
                div class="section-head" {
                    p class="eyebrow" { "MCP server" }
                    h2 { "Your agent signs in once and manages its own databases." }
                    p { "Add the server to Claude Code, Cursor or any MCP client. The agent signs in through your browser with OAuth, so no key is pasted into a prompt or a config file." }
                    ul class="checks" {
                        li { span { b { "Fourteen tools. " } span { "Build templates, start, list and delete databases, and manage its own connection." } } }
                        li { span { b { "No tool can create credentials. " } span { "A leaked token can give up access but can never mint a key or change how you sign in." } } }
                        li { span { b { "One click to cut it off. " } span { "Disconnect any client from Settings and its tokens stop working." } } }
                    }
                }
                figure class="fig" {
                    div class="fig-bar" { span { "connect an agent" } b { "OAuth" } }
                    div class="fig-body" {
                        p { span class="dim" { "$ " } "claude mcp add --transport http \\" }
                        p { "    pgsandbox https://pgsandbox.dev/mcp" }
                        div class="fig-rule" {}
                        p class="dim" { "tools" }
                        p { span class="who" { "build_template  " } "create_sandbox" }
                        p { span class="who" { "list_templates  " } "list_sandboxes" }
                        p { span class="who" { "delete_template " } "delete_sandbox" }
                        p class="dim" { "+ 8 for the account and its connections" }
                    }
                }
            }
        }
        section class="section" {
            div class="split" {
                figure class="fig fig-light" {
                    div class="fig-bar" { span { "fig. 2 — where a database runs" } b { "isolated" } }
                    div class="fig-body" {
                        p { span class="dim" { "network   " } "none" }
                        p { span class="dim" { "memory    " } "512 MB" }
                        p { span class="dim" { "cpu       " } "1" }
                        p { span class="dim" { "storage   " } "320 MiB, in memory" }
                        p { span class="dim" { "port      " } "none public" }
                        p { span class="dim" { "reached   " } "authenticated HTTPS tunnel" }
                        div class="fig-rule" {}
                        p class="ok" { "✓ deleted with everything in it" }
                    }
                }
                div class="section-head" {
                    p class="eyebrow" { "Isolation" }
                    h2 { "Every database runs alone." }
                    p { "Each one is its own PostgreSQL server in its own container, with no network access and fixed memory, CPU and disk. Databases and templates are private to your account." }
                    ul class="checks" {
                        li { span { b { "No public port. " } span { "Your code connects through a tunnel inside an authenticated HTTPS request." } } }
                        li { span { b { "A new password every time. " } span { "It is shown once when the database starts and is gone when the database is." } } }
                    }
                }
            }
        }
        section class="section" id="limits" {
            div class="section-head" {
                h2 { "Beta limits, stated plainly." }
                p { "These are the numbers the service enforces today. If your tests need more, say so when you ask for access." }
            }
            table class="spec" {
                tbody {
                    tr { th scope="row" { "Running databases per account" } td { "3" } }
                    tr { th scope="row" { "Saved templates per account" } td { "5" } }
                    tr { th scope="row" { "Lifetime" } td { "1 second to 3 hours" } }
                    tr { th scope="row" { "PostgreSQL" } td { "16, 17, 18" } }
                    tr { th scope="row" { "Extensions" } td { "pgcrypto, uuid-ossp, hstore, citext, pg_trgm, btree_gist" } }
                    tr { th scope="row" { "Storage per database" } td { "320 MiB, including PostgreSQL itself" } }
                    tr { th scope="row" { "Template SQL" } td { "up to 1 MiB, 12 seconds to run" } }
                    tr { th scope="row" { "Data" } td { "synthetic only" } }
                }
            }
        }
        section class="section" {
            div class="section-head" { h2 { "Questions people ask first" } }
            div class="faq" {
                details {
                    summary { "Can I put production data in it?" }
                    p { "No. Use synthetic data that has the shape of the real thing. A running database is disposable by design and can be lost during maintenance, and the terms do not cover personal or customer data." }
                }
                details {
                    summary { "How does my code connect?" }
                    p { "A database has no public port. The " code { "pg-cloud" } " wrapper opens a tunnel over an authenticated HTTPS connection, sets " code { "DATABASE_URL" } " for your command and asks for deletion when it exits. The " a href="/docs/api" { "API guide" } " shows the WebSocket contract if you would rather open the tunnel yourself." }
                }
                details {
                    summary { "What happens when a database expires?" }
                    p { "It is stopped and deleted together with its storage. The template it came from is untouched, so the next run starts another copy." }
                }
                details {
                    summary { "How is this different from database branching?" }
                    p { "A branch is a copy of a long-lived database. A PGSandbox database is built from SQL you supply and cannot outlive three hours, so there is nothing to keep in sync and nothing to forget to delete." }
                }
                details {
                    summary { "Why a waitlist?" }
                    p { "Capacity is limited during the beta, so we add accounts a few at a time. Every request is read by a person, and the reply comes from a real inbox." }
                }
            }
        }
        section class="band" {
            div {
                h2 { "Stop sharing one test database." }
                p { "Ask for access and tell us what your agents or CI run against today. We read every request." }
            }
            (join_form(join, "footer"))
        }
    }
}

/// The call to action of a site without accounts.
fn contact_button() -> Markup {
    html! { a class="btn btn-primary btn-lg" href={ "mailto:" (super::legal::CONTACT_EMAIL) } { "Get in touch" } }
}

/// The account summary shown when the hosted-database pages are not built in.
#[cfg(all(feature = "auth", not(feature = "api")))]
pub fn dashboard(user: &User) -> Markup {
    let billing_enabled = cfg!(feature = "stripe");
    let joined = user.created_at.format(format_description!("[day] [month repr:long] [year]")).unwrap_or_default();
    html! {
        section class="page" {
            h1 { "Dashboard" }
            p { "Create an API key in Settings. " a href="/docs/api" { "Start a hosted sandbox" } }
            @if billing_enabled { a class="btn" href="/billing" { "Billing" } }
            p class="lede" { "You're signed in as " strong { (user.email) } "." }
            div class="panel" {
                dl {
                    dt { "Email" } dd { (user.email) }
                    dt { "Member since" } dd { (joined) }
                    dt { "User ID" } dd { code { (user.id) } }
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg(feature = "auth")]
pub enum AuthKind {
    SignUp,
    SignIn,
}

/// `providers` are the configured sign-in providers as `(id, name)`, each shown
/// as a button below the email form (`google` and `github` features).
/// `turnstile` is the Cloudflare Turnstile site key; `None` renders no widget.
#[cfg(feature = "auth")]
pub fn auth(
    kind: AuthKind,
    email: &str,
    error: Option<&str>,
    providers: &[(&str, &str)],
    turnstile: Option<&str>,
) -> Markup {
    auth_invited(kind, email, error, providers, turnstile, false)
}

/// [`auth`] for an invited sign-up: the email is the invited address and cannot be changed.
#[cfg(feature = "auth")]
pub fn auth_invited(
    kind: AuthKind,
    email: &str,
    error: Option<&str>,
    providers: &[(&str, &str)],
    turnstile: Option<&str>,
    invited: bool,
) -> Markup {
    let continue_with = format!(
        "Sign up with your email, or continue with {}.",
        providers.iter().map(|(_, name)| *name).collect::<Vec<_>>().join(" or ")
    );
    let (heading, action, button, autocomplete, email_autocomplete) = match kind {
        AuthKind::SignUp => ("Create your account", "/sign-up", "Create account", "new-password", "email"),
        // `webauthn` lets the browser offer saved passkeys in the email field's autofill.
        AuthKind::SignIn => ("Welcome back", "/sign-in", "Sign in", "current-password", "username webauthn"),
    };
    let (subtitle, switch_prompt, switch_href, switch_label) = match kind {
        AuthKind::SignUp if !providers.is_empty() => {
            (continue_with.as_str(), "Already have an account?", "/sign-in", "Sign in")
        }
        AuthKind::SignUp => {
            ("Sign up with your email and a password.", "Already have an account?", "/sign-in", "Sign in")
        }
        AuthKind::SignIn => ("Sign in to pick up where you left off.", "No account yet?", "/sign-up", "Ask for access"),
    };
    html! {
        section class="page auth-page" {
            div class="auth-card" {
                header class="auth-head" {
                    h1 { (heading) }
                    p class="muted" { (subtitle) }
                }
                @if let Some(e) = error { p class="alert" role="alert" { (e) } }
                form class="form auth-form" method="post" action=(action) {
                    label { "Email"
                        input type="email" name="email" value=(email) required autocomplete=(email_autocomplete) autofocus[!invited] readonly[invited] placeholder="you@example.com";
                        @if invited { span class="hint" { "Your invitation is for this address." } }
                    }
                    label { "Password"
                        input type="password" name="password" required minlength="8" autocomplete=(autocomplete);
                        @if kind == AuthKind::SignUp { span class="hint" { "At least 8 characters." } }
                    }
                    @if let Some(site_key) = turnstile {
                        // api.js renders the challenge here and adds the `cf-turnstile-response` field.
                        div class="cf-turnstile" data-sitekey=(site_key) data-action=(action.trim_start_matches('/')) data-theme="auto" data-size="flexible" {}
                    }
                    button class="btn btn-primary btn-block" type="submit" { (button) }
                }
                @if !providers.is_empty() {
                    div class="auth-divider" { span { "or" } }
                    @for (id, name) in providers {
                        form class="auth-alt" method="post" action={ "/auth/" (id) } {
                            button class={ "btn btn-block " (id) "-button" } type="submit" { (provider_logo(id)) "Continue with " (name) }
                        }
                    }
                }
                @if kind == AuthKind::SignIn {
                    // Hidden until passkeys.js confirms the browser supports WebAuthn.
                    div class="auth-alt passkey-signin" hidden data-passkey-signin data-options-url="/passkeys/sign-in/options" data-sign-in-url="/passkeys/sign-in" {
                        @if providers.is_empty() { div class="auth-divider" { span { "or" } } }
                        button class="btn btn-block" type="button" data-passkey-button { (key_icon()) "Sign in with a passkey" }
                        p class="hint" data-passkey-status role="status" aria-live="polite" {}
                    }
                }
            }
            p class="muted small auth-switch" { (switch_prompt) " " a href=(switch_href) { (switch_label) } }
        }
    }
}

#[cfg(feature = "auth")]
fn provider_logo(id: &str) -> Markup {
    match id {
        "google" => google_logo(),
        "github" => github_logo(),
        _ => html! {},
    }
}

/// Google's standard "G" mark, drawn per its sign-in branding guidelines.
#[cfg(feature = "auth")]
fn google_logo() -> Markup {
    html! { svg class="google-logo" viewBox="0 0 48 48" aria-hidden="true" {
        path fill="#EA4335" d="M24 9.5c3.54 0 6.71 1.22 9.21 3.6l6.85-6.85C35.9 2.38 30.47 0 24 0 14.62 0 6.51 5.38 2.56 13.22l7.98 6.19C12.43 13.72 17.74 9.5 24 9.5z" {}
        path fill="#4285F4" d="M46.98 24.55c0-1.57-.15-3.09-.38-4.55H24v9.02h12.94c-.58 2.96-2.26 5.48-4.78 7.18l7.73 6c4.51-4.18 7.09-10.36 7.09-17.65z" {}
        path fill="#FBBC05" d="M10.53 28.59c-.48-1.45-.76-2.99-.76-4.59s.27-3.14.76-4.59l-7.98-6.19C.92 16.46 0 20.12 0 24c0 3.88.92 7.54 2.56 10.78l7.97-6.19z" {}
        path fill="#34A853" d="M24 48c6.48 0 11.93-2.13 15.89-5.81l-7.73-6c-2.15 1.45-4.92 2.3-8.16 2.3-6.26 0-11.57-4.22-13.47-9.91l-7.98 6.19C6.51 42.62 14.62 48 24 48z" {}
    } }
}

/// GitHub's Invertocat mark (Octicons `mark-github`), drawn in the text colour.
#[cfg(feature = "auth")]
fn github_logo() -> Markup {
    html! { svg class="github-logo" viewBox="0 0 16 16" aria-hidden="true" {
        path fill="currentColor" d="M8 0c4.42 0 8 3.58 8 8a8.013 8.013 0 0 1-5.45 7.59c-.4.08-.55-.17-.55-.38 0-.27.01-1.13.01-2.2 0-.75-.25-1.23-.54-1.48 1.78-.2 3.65-.88 3.65-3.95 0-.88-.31-1.59-.82-2.15.08-.2.36-1.02-.08-2.12 0 0-.67-.22-2.2.82-.64-.18-1.32-.27-2-.27-.68 0-1.36.09-2 .27-1.53-1.03-2.2-.82-2.2-.82-.44 1.1-.16 1.92-.08 2.12-.51.56-.82 1.28-.82 2.15 0 3.06 1.86 3.75 3.64 3.95-.23.2-.44.55-.51 1.07-.46.21-1.61.55-2.33-.66-.15-.24-.6-.83-1.23-.82-.67.01-.27.38.01.53.34.19.73.9.82 1.13.16.45.68 1.31 2.69.94 0 .67.01 1.3.01 1.49 0 .21-.15.45-.55.38A7.995 7.995 0 0 1 0 8c0-4.42 3.58-8 8-8Z" {}
    } }
}

#[cfg(feature = "auth")]
fn key_icon() -> Markup {
    html! { svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" {
        circle cx="7.5" cy="15.5" r="4.5" {}
        path d="M10.8 12.2 21 2m-3 3 3 3m-6 0 3 3" {}
    } }
}

pub fn not_found() -> Markup {
    html! {
        section class="page" {
            h1 { "Page not found" }
            p class="lede" { "There's nothing at this address." }
            a class="btn" href="/" { "Back home" }
        }
    }
}

#[cfg(feature = "stripe")]
pub fn billing(
    status: &crate::billing::BillingStatus,
    config: Option<&crate::billing::Config>,
    message: Option<&str>,
) -> Markup {
    html! {
        section class="page narrow" {
            h1 { "Billing" }
            @if let Some(message) = message { p class="alert" role="status" { (message) } }
            @if status.is_admin {
                p { strong { "Admin access" } }
                p { "Your admin role includes all paid features. No payment is required." }
                @if status.subscription_status.as_deref().is_some_and(|s| !matches!(s, "canceled" | "incomplete_expired")) {
                    p class="muted" { "Your existing subscription is unchanged. Use Manage billing to cancel it if you no longer need it." }
                }
            }
            @if status.paid { p { "Your one-time purchase is confirmed." } }
            @if let Some(subscription) = &status.subscription_status {
                p { "Subscription: " strong { (subscription) } }
                @if status.cancel_at_period_end { p { "Your subscription will end at the end of the current billing period." } }
            }
            @if let Some(config) = config {
                @if !status.is_admin && !status.paid && !status.subscription_status.as_deref().is_some_and(|s| !matches!(s, "canceled" | "incomplete_expired")) {
                    p class="lede" { "Choose a plan. Review the price and payment details securely on Stripe." }
                    form class="form" method="post" action="/billing" {
                        @if config.subscriptions_enabled() { button class="btn btn-primary" name="mode" value="subscription" type="submit" { "Subscribe" } }
                        @if config.payments_enabled() { button class="btn" name="mode" value="payment" type="submit" { "Pay once" } }
                    }
                }
                @if status.has_customer {
                    form method="post" action="/billing/portal" { button class="btn" type="submit" { "Manage billing" } }
                    p class="muted small" { "Update your payment method, view invoices, or cancel your subscription on Stripe." }
                }
            } @else if !status.is_admin { p { "Billing is not configured yet." } }
            a href="/dashboard" { "Back to dashboard" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn homepage_content_and_headings_are_readable_without_javascript() {
        // This fragment is the homepage's main content, rendered without scripts.
        // Inspect Maud's generated tags and text without adding a parser dependency.
        let html = home(&Join::SignUp).into_string();
        let mut previous = 0;
        let mut h1_count = 0;
        for element in html.split('<').skip(1) {
            let (tag, text) = element.split_once('>').unwrap();
            let tag = tag.split_ascii_whitespace().next().unwrap();
            if let [b'h', level @ b'1'..=b'6'] = tag.as_bytes() {
                let level = level - b'0';
                assert!(level <= previous + 1, "heading hierarchy skips H{previous} to H{level}");
                assert!(!text.trim().is_empty(), "headings must have text");
                h1_count += usize::from(level == 1);
                previous = level;
            }
        }
        assert_eq!(h1_count, 1, "homepage needs exactly one H1");
    }

    #[cfg(feature = "auth")]
    #[test]
    fn auth_pages_put_google_below_the_email_form() {
        for kind in [AuthKind::SignUp, AuthKind::SignIn] {
            let page = auth(kind, "", None, &[("google", "Google")], None).into_string();
            let email = page.find("type=\"email\"").unwrap();
            let google = page.find("action=\"/auth/google\"").unwrap();
            assert!(email < google, "Google must follow the email form");
            assert!(page.contains("Continue with Google") && page.contains("class=\"google-logo\""));
            if kind == AuthKind::SignUp {
                assert!(page.contains("or continue with Google"));
            }
            let without = auth(kind, "", None, &[], None).into_string();
            assert!(!without.contains("/auth/google") && !without.contains("Google"));
        }
    }

    #[cfg(feature = "auth")]
    #[test]
    fn turnstile_widget_sits_inside_the_email_form_only_when_configured() {
        for (kind, action) in [(AuthKind::SignUp, "sign-up"), (AuthKind::SignIn, "sign-in")] {
            let page = auth(kind, "", None, &[], Some("0x4AAAAtest")).into_string();
            let widget = page.find("class=\"cf-turnstile\"").expect("widget rendered");
            let form_end = page.find("</form>").unwrap();
            assert!(widget < form_end, "the widget's token must be submitted with the email form");
            assert!(page.contains("data-sitekey=\"0x4AAAAtest\""));
            assert!(page.contains(&format!("data-action=\"{action}\"")));
            assert!(!auth(kind, "", None, &[], None).into_string().contains("cf-turnstile"));
        }
    }
}
