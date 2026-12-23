//! Databases, Templates and Connect: the signed-in product pages.
use crate::console::{Created, EXTENSIONS, Flash, MAX_SANDBOXES, MAX_TEMPLATES, MAX_TTL, Sandbox, Template, VERSIONS};
use maud::{Markup, html};

/// `2 h 14 min`, `48 s`: how long until a database deletes itself.
pub fn left(seconds: i64) -> String {
    match seconds {
        s if s >= 3600 => format!("{} h {} min", s / 3600, (s % 3600) / 60),
        s if s >= 60 => format!("{} min", s / 60),
        s => format!("{s} s"),
    }
}

/// The first block of a database id, enough to tell rows apart.
fn short(id: &str) -> &str {
    id.split('-').next().unwrap_or(id)
}

fn flash(flash: &Flash) -> Markup {
    html! {
        @if let Some(error) = &flash.error { p class="alert" role="alert" { (error) } }
        @if let Some(notice) = &flash.notice { p class="alert" role="status" { (notice) } }
    }
}

/// Filled and empty slots, with the count in words for screen readers.
fn quota(used: usize, max: usize, noun: &str) -> Markup {
    html! {
        p class="quota" {
            span aria-hidden="true" { @for slot in 0..max { i class=[(slot < used).then_some("on")] {} " " } }
            (used) " of " (max) " " (noun)
        }
    }
}

fn version_select(selected: Option<u8>) -> Markup {
    html! {
        label { "PostgreSQL"
            select name="version" {
                @for version in VERSIONS { option value=(version) selected[selected.unwrap_or(16) == version] { (version) } }
            }
        }
    }
}

fn extension_boxes(selected: &[String]) -> Markup {
    html! {
        fieldset {
            legend { "Extensions" }
            div class="checks-row" {
                @for name in EXTENSIONS {
                    label { input type="checkbox" name="extensions" value=(name) checked[selected.iter().any(|s| s == name)]; (name) }
                }
            }
        }
    }
}

pub fn databases(running: &[Sandbox], saved: &[Template], notice: &Flash, created: Option<&Created>) -> Markup {
    let full = running.len() >= MAX_SANDBOXES;
    html! {
        section class="page" {
            div class="page-head" {
                div {
                    h1 { "Databases" }
                    p { "Temporary PostgreSQL databases running on your account. Each one deletes itself." }
                }
                (quota(running.len(), MAX_SANDBOXES, "running"))
            }
            (flash(notice))
            @if let Some(db) = created {
                section class="secret" aria-labelledby="created-heading" {
                    h2 id="created-heading" { "Your database is running. Copy the password now." }
                    p { "This is the only time the password is shown. It stops working when the database is deleted, in " (left(db.remaining)) " at the latest." }
                    dl {
                        dt { "ID" } dd { (db.id) }
                        dt { "PostgreSQL" } dd { (db.version) }
                        dt { "User" } dd { (db.user) }
                        dt { "Database" } dd { (db.database) }
                        dt { "Password" } dd { (db.password) }
                    }
                    p class="hint" { "A database has no public port. Open a tunnel with your API key as described on " a href="/connect" { "Connect" } "." }
                }
            }
            section class="card" aria-labelledby="running-heading" {
                div class="card-head" { h2 id="running-heading" { "Running now" } }
                @if running.is_empty() {
                    div class="empty" {
                        p { "No databases are running." }
                        p class="small" { "Start one below, or let your agent or CI start one. See " a href="/connect" { "Connect" } "." }
                    }
                } @else {
                    ul class="rows" {
                        @for db in running {
                            li {
                                span class="id" title=(db.id) { (short(&db.id)) }
                                span class="badge badge-quiet" { "pg " (db.version) }
                                div class="life" {
                                    progress class="life-bar" value=(db.remaining) max=(MAX_TTL) { (left(db.remaining)) }
                                    span { (left(db.remaining)) " left" }
                                }
                                form method="post" action="/dashboard" {
                                    input type="hidden" name="action" value="delete";
                                    input type="hidden" name="id" value=(db.id);
                                    button class="btn btn-sm btn-danger" type="submit" aria-label={ "Delete database " (short(&db.id)) } { "Delete" }
                                }
                            }
                        }
                    }
                }
            }
            section class="card" aria-labelledby="start-heading" {
                div class="card-head" {
                    h2 id="start-heading" { "Start a database" }
                    @if full { span class="badge badge-amber" { "All 3 slots in use" } }
                }
                div class="card-body" {
                    form class="form" method="post" action="/dashboard" {
                        input type="hidden" name="action" value="create";
                        div class="form-row" {
                            label { "Start from"
                                select name="template" {
                                    option value="" { "An empty database" }
                                    @for template in saved { option value=(template.name) { (template.name) " (pg " (template.version) ")" } }
                                }
                            }
                            label { "Delete after"
                                select name="minutes" {
                                    option value="10" { "10 minutes" }
                                    option value="30" { "30 minutes" }
                                    option value="60" { "1 hour" }
                                    option value="180" selected { "3 hours" }
                                }
                            }
                            (version_select(None))
                        }
                        (extension_boxes(&[]))
                        p class="hint" { "Version and extensions apply to an empty database. A template brings its own." }
                        button class="btn btn-primary" type="submit" disabled[full] { "Start database" }
                    }
                }
            }
        }
    }
}

/// What the build form held when it was refused, so nothing has to be typed twice.
#[derive(Default)]
pub struct Draft<'a> {
    pub name: &'a str,
    pub version: Option<u8>,
    pub extensions: &'a [String],
    pub sql: &'a str,
}

pub fn templates(saved: &[Template], notice: &Flash, draft: &Draft<'_>) -> Markup {
    let full = saved.len() >= MAX_TEMPLATES;
    html! {
        section class="page" {
            div class="page-head" {
                div {
                    h1 { "Templates" }
                    p { "A template is your schema and seed data, run once and saved. Every database you start from it begins identical." }
                }
                (quota(saved.len(), MAX_TEMPLATES, "saved"))
            }
            (flash(notice))
            section class="card" aria-labelledby="saved-heading" {
                div class="card-head" { h2 id="saved-heading" { "Saved templates" } }
                @if saved.is_empty() {
                    div class="empty" {
                        p { "No templates yet." }
                        p class="small" { "Build one below from the SQL that creates your tables and test rows." }
                    }
                } @else {
                    ul class="rows two" {
                        @for template in saved {
                            li {
                                span class="name mono" { (template.name) }
                                span class="badge badge-quiet" { "pg " (template.version) }
                                form method="post" action="/templates" {
                                    input type="hidden" name="action" value="delete";
                                    input type="hidden" name="name" value=(template.name);
                                    button class="btn btn-sm btn-danger" type="submit" aria-label={ "Delete template " (template.name) } { "Delete" }
                                }
                            }
                        }
                    }
                }
            }
            section class="card" aria-labelledby="build-heading" {
                div class="card-head" {
                    h2 id="build-heading" { "Build a template" }
                    @if full { span class="badge badge-amber" { "All 5 slots in use" } }
                }
                div class="card-body" {
                    form class="form" method="post" action="/templates" {
                        input type="hidden" name="action" value="build";
                        div class="form-row" {
                            label { "Name"
                                input name="name" required maxlength="48" pattern="[a-z][a-z0-9_\\-]{0,47}" autocomplete="off" spellcheck="false" placeholder="orders-v1" value=(draft.name);
                                span class="hint" { "Lowercase letters, digits, hyphens and underscores. Templates cannot be changed, so put a version in the name." }
                            }
                            (version_select(draft.version))
                        }
                        (extension_boxes(draft.extensions))
                        label { "SQL"
                            textarea class="code" name="sql" rows="12" spellcheck="false" placeholder="create table orders (id bigint primary key, total numeric not null);\ninsert into orders values (1, 42.00);" { (draft.sql) }
                            span class="hint" { "Plain SQL only, with synthetic data. It runs once with a 12 second limit. This form takes up to 48 KB; send larger files through the API." }
                        }
                        button class="btn btn-primary" type="submit" disabled[full] { "Build template" }
                    }
                }
            }
        }
    }
}

/// Instructions an agent can follow on its own to connect and start using the service.
pub fn agent_prompt(site_url: &str) -> String {
    format!(
        "Set up PGSandbox for this project. PGSandbox gives each test run its own temporary PostgreSQL database.\n\n\
         1. Add the MCP server {site_url}/mcp to your MCP configuration. It uses Streamable HTTP and OAuth. In Claude Code the command is:\n   \
         claude mcp add --transport http pgsandbox {site_url}/mcp\n\
         2. Ask me to finish the browser sign-in when it opens. Do not ask me for an API key.\n\
         3. Call get_account to confirm which account you are connected as.\n\
         4. Read this project's migrations or schema. Call build_template with that SQL and a small set of made-up seed rows. Name it after the project with a version, for example myapp-v1. Never use production data.\n\
         5. When you need a database for tests, call create_sandbox with that template and the shortest ttl_seconds that covers the run. The password is returned once: keep it out of logs, commits and pull request comments.\n\
         6. Call delete_sandbox when the run ends.\n\n\
         Limits: 3 running databases, 5 templates, 3 hours at most per database. Docs: {site_url}/docs/mcp and {site_url}/llms.txt"
    )
}

pub fn connect(site_url: &str, keys: usize) -> Markup {
    html! {
        section class="page" {
            div class="page-head" {
                div {
                    h1 { "Connect" }
                    p { "Start databases from an agent, from CI or from a script." }
                }
            }
            section class="card" aria-labelledby="prompt-heading" {
                div class="card-head" { h2 id="prompt-heading" { "Let your agent set itself up" } }
                div class="card-body" {
                    p { "Paste this into Claude Code, Cursor or another coding agent. It adds the MCP server, asks you to sign in, and builds a first template from your project." }
                    pre class="prompt" id="agent-prompt" { (agent_prompt(site_url)) }
                    div class="copy-row" {
                        button class="btn btn-primary" type="button" data-copy="agent-prompt" { "Copy prompt" }
                        span data-copy-status role="status" aria-live="polite" {}
                    }
                }
            }
            section class="card" aria-labelledby="agent-heading" {
                div class="card-head" { h2 id="agent-heading" { "Or connect an agent by hand" } span class="badge" { "MCP with OAuth" } }
                ol class="guide" {
                    li { div {
                        h3 { "Add the server to your client" }
                        p { "Claude Code shown here. Other clients take the same address in their MCP settings." }
                        pre class="snippet" { "claude mcp add --transport http pgsandbox " (site_url) "/mcp" }
                    } }
                    li { div {
                        h3 { "Sign in when the browser opens" }
                        p { "The client gets its own token. You can end the connection at any time under " a href="/settings#connected-apps" { "Connected apps" } "." }
                    } }
                    li { div {
                        h3 { "Ask it to start a database" }
                        p { "The agent can build templates and start, list and delete databases. It cannot create API keys or change how you sign in. " a href="/docs/mcp" { "All tools" } "." }
                    } }
                }
            }
            section class="card" aria-labelledby="ci-heading" {
                div class="card-head" { h2 id="ci-heading" { "CI or a script, with an API key" } }
                ol class="guide" {
                    li { div {
                        h3 { "Create a key" }
                        p {
                            @if keys == 0 { "You have no API keys yet. " } @else { "You have " (keys) " API " (if keys == 1 { "key" } else { "keys" }) ". " }
                            a href="/settings#api-keys" { "Create or revoke keys in Settings" } ". Store the key as a secret in your CI."
                        }
                    } }
                    li { div {
                        h3 { "Wrap your test command" }
                        p { "The wrapper starts a database, opens a private tunnel, sets " code { "DATABASE_URL" } " for your command and asks for deletion when it exits." }
                        pre class="snippet" { "export PGSANDBOX_API_KEY=sr_…\n./pg-cloud --template orders-v1 -- npm test" }
                    } }
                    li { div {
                        h3 { "Or call the API yourself" }
                        pre class="snippet" { "curl -fsS " (site_url) "/api/v1/sandboxes \\\n  -H \"Authorization: Bearer $PGSANDBOX_API_KEY\" \\\n  -H 'Content-Type: application/json' -d '{\"template\":\"orders-v1\",\"ttl_seconds\":600}'" }
                        p { a href="/docs/api" { "API guide" } " · " a href="/api/v1/docs" { "Reference" } }
                    } }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifetimes_read_naturally() {
        assert_eq!(left(0), "0 s");
        assert_eq!(left(59), "59 s");
        assert_eq!(left(60), "1 min");
        assert_eq!(left(3599), "59 min");
        assert_eq!(left(8040), "2 h 14 min");
        assert_eq!(left(10800), "3 h 0 min");
    }

    #[test]
    fn a_full_account_cannot_start_another_database() {
        let running: Vec<Sandbox> =
            (0..3).map(|n| Sandbox { id: format!("0000000{n}-aaaa"), version: 17, remaining: 600 }).collect();
        let page = databases(&running, &[], &Flash::default(), None).into_string();
        assert!(page.contains("3 of 3 running") && page.contains("All 3 slots in use"));
        assert!(page.contains("type=\"submit\" disabled"));
        assert_eq!(page.matches("name=\"action\" value=\"delete\"").count(), 3);
        let empty = databases(&[], &[], &Flash::default(), None).into_string();
        assert!(empty.contains("No databases are running.") && !empty.contains("type=\"submit\" disabled"));
    }

    #[test]
    fn the_password_appears_once_and_only_in_the_secret_panel() {
        let created = Created {
            id: "7f3a9c2e-0000".into(),
            version: 17,
            user: "tester".into(),
            database: "postgres".into(),
            password: "s3cr3t<&>".into(),
            remaining: 600,
        };
        let page = databases(&[], &[], &Flash::default(), Some(&created)).into_string();
        assert_eq!(page.matches("s3cr3t&lt;&amp;&gt;").count(), 1, "shown once, escaped");
        assert!(page.contains("only time the password is shown"));
    }
}
