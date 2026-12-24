//! The Model Context Protocol (MCP) server, mounted at `/mcp` when the
//! `mcp` feature is enabled. It lets coding agents (Claude Code, Cursor and
//! anything else speaking MCP's Streamable HTTP transport) run the product
//! as tools.
//!
//! The protocol and transport live in `app_core::mcp`: stateless
//! JSON-RPC over `POST`, version negotiation, error codes and the result
//! helpers. This module only describes the tools. Requests authenticate
//! with an OAuth access token or a personal API key ([`ApiUser`]), so the
//! `mcp` feature depends on `api`; browser sessions are never accepted.
//!
//! Every tool is the twin of a JSON API endpoint and calls the same function
//! (`api::managed`, `api::account`, `api::admin`), so a tool and its endpoint
//! return the same document. Add a tool in [`tools`] (the schema the model
//! sees) and [`call`] (what runs); report failures the model can fix with
//! [`tool_error`] so it can retry with better input.

use crate::SharedState;
use crate::api::{self, ApiError, ApiUser};
use app_auth::User;
use app_core::mcp::{Server, Tools, tool_error, tool_result};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use serde_json::{Value, json};
use std::borrow::Cow;
use std::sync::LazyLock;

pub const PATH: &str = "/mcp";

/// What `initialize` tells a client. Built once; the title is the product name.
static SERVER: LazyLock<Server> = LazyLock::new(|| Server {
    name: env!("CARGO_PKG_NAME"),
    title: crate::views::SITE_NAME,
    version: env!("CARGO_PKG_VERSION"),
    instructions: Cow::Owned(format!(
        "{} starts temporary PostgreSQL databases for tests and coding agents. Every tool runs as the account this \
         connection signed in with; call get_account first to see which account that is. Typical flow: \
         create_sandbox for a task or test run (empty, or from a template by name), run_sql and get_schema to work \
         in it without any connection setup, delete_sandbox when done (databases also delete themselves at \
         expires_at). To reuse a prepared database, save_template once migrations and seed data are in place, \
         then start every later database from that name. A database a CI run left behind for you is reached the \
         same way: list_sandboxes shows its label, run_sql investigates it. create_sandbox returns the database \
         password and token exactly once: keep them out of logs and commits. Use synthetic data only, never \
         production data. An account may run 3 databases and keep 5 templates at a time.",
        crate::views::SITE_NAME
    )),
});

/// `POST /mcp`. The key is checked by the extractor before any JSON-RPC is read.
pub async fn handle(
    State(state): State<SharedState>,
    ApiUser(user): ApiUser,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    app_core::mcp::handle(&SERVER, &ProductTools { state: &state, user: &user }, &headers, &body).await
}

struct ProductTools<'a> {
    state: &'a SharedState,
    user: &'a User,
}

impl Tools for ProductTools<'_> {
    fn list(&self) -> Vec<Value> {
        tools()
    }

    async fn call(&self, name: &str, arguments: Value) -> anyhow::Result<Option<Value>> {
        Ok(Some(match call(self.state, self.user, name, arguments).await {
            Ok(Some(result)) => result,
            Ok(None) => return Ok(None),
            Err(ApiError::Status(status, message)) => tool_error(status, &message),
            Err(ApiError::Internal(error)) => return Err(error),
        }))
    }
}

fn tool(name: &str, title: &str, description: &str, schema: Value, read_only: bool, destructive: bool) -> Value {
    json!({
        "name": name, "title": title, "description": description, "inputSchema": schema,
        "annotations": {
            "readOnlyHint": read_only, "destructiveHint": destructive,
            "idempotentHint": read_only || destructive, "openWorldHint": false,
        },
    })
}

fn no_arguments() -> Value {
    json!({ "type": "object", "properties": {}, "additionalProperties": false })
}

fn one_id(description: &str) -> Value {
    json!({
        "type": "object", "additionalProperties": false, "required": ["id"],
        "properties": { "id": { "type": "string", "format": "uuid", "description": description } },
    })
}

const EXTENSIONS: [&str; 6] = ["pgcrypto", "uuid-ossp", "hstore", "citext", "pg_trgm", "btree_gist"];
const NAME_PATTERN: &str = "^[a-z][a-z0-9_-]{0,47}$";

/// The `tools/list` document: one entry per tool with the JSON Schema of
/// its arguments. Describe each tool for a model, not a programmer: say
/// what it returns and when to use it.
pub fn tools() -> Vec<Value> {
    vec![
        tool(
            "get_account",
            "Account",
            "The account this connection acts as: id, email, name, admin flag and join date. Call it first to confirm which account the tools act as.",
            no_arguments(),
            true,
            false,
        ),
        tool(
            "update_profile",
            "Rename account",
            "Change the display name on the account and return the updated account. Email, password and sign-in methods can only be changed in the browser.",
            json!({
                "type": "object", "additionalProperties": false, "required": ["name"],
                "properties": { "name": { "type": "string", "maxLength": 100, "description": "The new display name; an empty string clears it." } },
            }),
            false,
            false,
        ),
        tool(
            "list_sandboxes",
            "Running databases",
            "The temporary databases this account is running now, each with its id, PostgreSQL major version, expires_at (Unix seconds), the template it started from and its label (for example the pull request a CI run kept it for). Use it to find a database to inspect with run_sql, an id to delete, or how many of the 3 slots are free.",
            no_arguments(),
            true,
            false,
        ),
        tool(
            "create_sandbox",
            "Start a database",
            "Start a temporary PostgreSQL database and return its id, expires_at, user, database, connect_path, password and token. The password and token are returned only here, once. Start empty (optionally choosing a version and extensions) or from a template by name; a template fixes the version and extensions, so do not pass them with it. Use run_sql and get_schema with the id straight away; no connection setup is needed. The token is a credential for this one database only, safe to hand to a test process in place of an API key. The database deletes itself at expires_at.",
            json!({
                "type": "object", "additionalProperties": false,
                "properties": {
                    "template": { "type": "string", "pattern": NAME_PATTERN, "description": "Name of a template from list_templates to copy. Omit for an empty database." },
                    "version": { "type": "integer", "enum": [13, 14, 15, 16, 17, 18], "description": "PostgreSQL major version for an empty database. Default 16." },
                    "extensions": { "type": "array", "items": { "type": "string", "enum": EXTENSIONS }, "uniqueItems": true, "description": "Extensions to create in an empty database." },
                    "ttl_seconds": { "type": "integer", "minimum": 1, "maximum": 10800, "description": "Lifetime in seconds. Default and maximum 10800 (three hours). Prefer the shortest that covers the run." },
                    "label": { "type": "string", "maxLength": 80, "pattern": "^[A-Za-z0-9 ._/#:@-]{1,80}$", "description": "A short note shown in list_sandboxes, such as the task or pull request this database serves." },
                },
            }),
            false,
            false,
        ),
        tool(
            "delete_sandbox",
            "Delete a database",
            "Stop and delete a running database before it expires, freeing its slot. Its data is gone for good. Templates are not affected.",
            one_id("The database id from create_sandbox or list_sandboxes."),
            false,
            true,
        ),
        tool(
            "run_sql",
            "Run SQL",
            "Run one or more SQL statements in a running database and return the last statement's result: status (such as SELECT 3), columns, and rows with every value as PostgreSQL text or null. At most 1000 rows and about 256 KB come back; truncated says when more existed, so add LIMIT or aggregate. Statements run as the database's own role with a 12 second limit; several statements in one call share a transaction. A failing statement returns PostgreSQL's error code, message, detail, hint and position so you can correct it.",
            json!({
                "type": "object", "additionalProperties": false, "required": ["id", "sql"],
                "properties": {
                    "id": { "type": "string", "format": "uuid", "description": "The database id from create_sandbox or list_sandboxes." },
                    "sql": { "type": "string", "description": "Plain SQL. No psql backslash commands." },
                },
            }),
            false,
            false,
        ),
        tool(
            "get_schema",
            "Schema",
            "Describe a running database in one document: every table with its exact row count, columns (type, nullable, default), constraints, indexes and triggers, plus views, enums, functions and extensions. Call it before writing queries, and before and after a migration to see exactly what the migration changed.",
            one_id("The database id from create_sandbox or list_sandboxes."),
            true,
            false,
        ),
        tool(
            "save_template",
            "Save database as template",
            "Save a running database, with its schema and data as they are now, as a named template that create_sandbox can copy in about a second. An existing template of that name is replaced. Use it after running migrations and seed data with any tool, so later databases skip that work. The database keeps running, but connections open at that moment are dropped while it restarts.",
            json!({
                "type": "object", "additionalProperties": false, "required": ["id", "name"],
                "properties": {
                    "id": { "type": "string", "format": "uuid", "description": "The database id from create_sandbox or list_sandboxes." },
                    "name": { "type": "string", "pattern": NAME_PATTERN, "description": "The template to create or replace: a lowercase letter, then lowercase letters, digits, hyphens or underscores, up to 48 characters." },
                },
            }),
            false,
            false,
        ),
        tool(
            "list_templates",
            "Templates",
            "The reusable snapshots saved on this account, each with its name and PostgreSQL major version. Pass a name to create_sandbox to start a database from it.",
            no_arguments(),
            true,
            false,
        ),
        tool(
            "build_template",
            "Build a template",
            "Run plain SQL (schema and synthetic seed data) in a fresh database and save the result as a named template that create_sandbox can copy. The name must be new; to replace a template or to build one with a migration tool, use save_template on a running database instead. The SQL runs as one statement batch with a 12 second limit and may not use psql backslash commands. Never include production data.",
            json!({
                "type": "object", "additionalProperties": false, "required": ["name"],
                "properties": {
                    "name": { "type": "string", "pattern": NAME_PATTERN, "description": "A new name: a lowercase letter, then lowercase letters, digits, hyphens or underscores, up to 48 characters." },
                    "sql": { "type": "string", "description": "Plain SQL to run. The whole request must stay under 1 MiB." },
                    "version": { "type": "integer", "enum": [13, 14, 15, 16, 17, 18], "description": "PostgreSQL major version. Default 16." },
                    "extensions": { "type": "array", "items": { "type": "string", "enum": EXTENSIONS }, "uniqueItems": true, "description": "Extensions to create before the SQL runs." },
                },
            }),
            false,
            false,
        ),
        tool(
            "delete_template",
            "Delete a template",
            "Delete a saved template by name, freeing one of the 5 template slots. Databases already started from it keep running.",
            json!({
                "type": "object", "additionalProperties": false, "required": ["name"],
                "properties": { "name": { "type": "string", "pattern": NAME_PATTERN, "description": "The template name from list_templates." } },
            }),
            false,
            true,
        ),
        tool(
            "list_api_keys",
            "API keys",
            "The account's API keys by id, name and prefix, with when each was created and last used. Secrets are never returned; new keys are created in Settings in the browser.",
            no_arguments(),
            true,
            false,
        ),
        tool(
            "revoke_api_key",
            "Revoke an API key",
            "Revoke an API key by id. Requests using it fail from then on, including this connection if it uses that key.",
            one_id("The key id from list_api_keys."),
            false,
            true,
        ),
        tool(
            "list_connected_apps",
            "Connected apps",
            "The applications signed in to this account through OAuth, such as MCP clients, with when each connected, was last used and expires.",
            no_arguments(),
            true,
            false,
        ),
        tool(
            "disconnect_app",
            "Disconnect an app",
            "Disconnect an application by id so its tokens stop working, including this connection if it is that application.",
            one_id("The connection id from list_connected_apps."),
            false,
            true,
        ),
        tool(
            "list_waitlist",
            "Waitlist (admin)",
            "Admin accounts only. People who asked for access, newest first, with their note and a status of waiting, invited or joined.",
            no_arguments(),
            true,
            false,
        ),
        tool(
            "invite_waitlist_entry",
            "Invite from waitlist (admin)",
            "Admin accounts only. Email a private sign-up link to a waitlist entry. Inviting again replaces the earlier link. Only invite people the account owner has asked you to invite.",
            one_id("The entry id from list_waitlist."),
            false,
            false,
        ),
    ]
}

/// Tool arguments as the same type the API endpoint takes, so both validate alike.
fn arguments<T: serde::de::DeserializeOwned>(arguments: Value) -> Result<T, ApiError> {
    let arguments = if arguments.is_null() { json!({}) } else { arguments };
    serde_json::from_value(arguments)
        .map_err(|error| ApiError::status(axum::http::StatusCode::BAD_REQUEST, format!("Invalid arguments: {error}.")))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ById {
    id: uuid::Uuid,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct BySql {
    id: uuid::Uuid,
    sql: String,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveAs {
    id: uuid::Uuid,
    name: String,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ByName {
    name: String,
}

/// How many items a listing holds, for the sentence the model reads first.
fn count(document: &Value, key: &str) -> usize {
    document[key].as_array().map_or(0, Vec::len)
}

/// Run one tool. `Ok(None)` means the name is unknown; the protocol layer
/// turns that into an "unknown tool" error that lists the known names.
async fn call(state: &SharedState, user: &User, name: &str, args: Value) -> Result<Option<Value>, ApiError> {
    use crate::api::{account, admin, managed};
    Ok(Some(match name {
        "get_account" => {
            let account = api::account_json(state, user).await?;
            let who = match account["name"].as_str() {
                Some(name) if !name.is_empty() => format!("{name} <{}>", user.email),
                _ => user.email.clone(),
            };
            tool_result(format!("This connection acts as {who}."), account)
        }
        "update_profile" => {
            let updated = account::update_profile(state, user, &arguments(args)?).await?;
            tool_result("The account name was updated.", updated)
        }
        "list_sandboxes" => {
            let listing = managed::list_sandboxes(state, user.id).await?;
            tool_result(format!("{} of 3 databases are running.", count(&listing, "sandboxes")), listing)
        }
        "create_sandbox" => {
            let created = managed::create_sandbox(state, user, &arguments(args)?).await?;
            tool_result(
                "The database is running. Its password and token appear only in this result; do not log or commit them. \
                 Use run_sql and get_schema with its id, or connect a PostgreSQL client through connect_path with \
                 the pg-cloud wrapper or an authenticated WebSocket.",
                created,
            )
        }
        "delete_sandbox" => {
            let ById { id } = arguments(args)?;
            tool_result("The database was deleted.", managed::delete_sandbox(state, user.id, id).await?)
        }
        "run_sql" => {
            let BySql { id, sql } = arguments(args)?;
            let result = managed::run_sql(state, user.id, id, &sql).await?;
            let rows = count(&result, "rows");
            let more = if result["truncated"] == true { " The result was truncated; narrow the query." } else { "" };
            tool_result(format!("{}: {rows} rows returned.{more}", result["status"].as_str().unwrap_or("Done")), result)
        }
        "get_schema" => {
            let ById { id } = arguments(args)?;
            let schema = managed::describe_schema(state, user.id, id).await?;
            tool_result(format!("The database has {} tables.", count(&schema, "tables")), schema)
        }
        "save_template" => {
            let SaveAs { id, name } = arguments(args)?;
            let saved = managed::save_template(state, user.id, id, &name).await?;
            tool_result("The template is saved. Pass its name to create_sandbox.", saved)
        }
        "list_templates" => {
            let listing = managed::list_templates(state, user.id).await?;
            tool_result(format!("{} of 5 templates are saved.", count(&listing, "templates")), listing)
        }
        "build_template" => {
            let built = managed::build_template(state, user.id, &arguments(args)?).await?;
            tool_result("The template is ready. Pass its name to create_sandbox.", built)
        }
        "delete_template" => {
            let ByName { name } = arguments(args)?;
            tool_result("The template was deleted.", managed::delete_template(state, user.id, &name).await?)
        }
        "list_api_keys" => {
            let listing = account::list_keys(state, user).await?;
            tool_result(format!("The account has {} API keys.", count(&listing, "keys")), listing)
        }
        "revoke_api_key" => {
            let ById { id } = arguments(args)?;
            tool_result("The API key was revoked.", account::revoke_key(state, user, id).await?)
        }
        "list_connected_apps" => {
            let listing = account::list_apps(state, user).await?;
            tool_result(format!("{} applications are connected.", count(&listing, "apps")), listing)
        }
        "disconnect_app" => {
            let ById { id } = arguments(args)?;
            tool_result("The application was disconnected.", account::disconnect_app(state, user, id).await?)
        }
        "list_waitlist" => {
            let listing = admin::list_waitlist(state, user).await?;
            tool_result(format!("{} people are on the waitlist.", count(&listing, "entries")), listing)
        }
        "invite_waitlist_entry" => {
            let ById { id } = arguments(args)?;
            let invited = admin::invite(state, user, id).await?;
            tool_result(
                format!("An invitation was emailed to {}.", invited["email"].as_str().unwrap_or("them")),
                invited,
            )
        }
        _ => return Ok(None),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_is_described_for_a_model() {
        let tools = tools();
        assert_eq!(tools[0]["name"], "get_account");
        let mut names = std::collections::HashSet::new();
        for tool in &tools {
            let name = tool["name"].as_str().unwrap();
            assert!(names.insert(name), "{name} is listed twice");
            assert!(tool["description"].as_str().unwrap().len() > 40, "{name}");
            assert_eq!(tool["inputSchema"]["type"], "object", "{name}");
            assert_eq!(tool["inputSchema"]["additionalProperties"], false, "{name}");
            assert!(tool["annotations"]["readOnlyHint"].is_boolean(), "{name}");
            // A tool that only reads never claims to destroy, and the reverse.
            let read_only = tool["annotations"]["readOnlyHint"] == true;
            let destructive = tool["annotations"]["destructiveHint"] == true;
            assert!(!(read_only && destructive), "{name}");
            assert_eq!(read_only, name.starts_with("get_") || name.starts_with("list_"), "{name}");
            assert_eq!(
                destructive,
                ["delete_", "revoke_", "disconnect_"].iter().any(|prefix| name.starts_with(prefix)),
                "{name}"
            );
        }
        assert!(SERVER.instructions.contains("get_account"));
        assert_eq!(SERVER.title, crate::views::SITE_NAME);
    }
}
