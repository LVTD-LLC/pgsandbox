//! A stand-in for the isolated worker: remembers databases and templates per
//! owner and enforces the same quotas, so tests can drive the API, the MCP
//! tools and the dashboard without Docker.
use axum::Router;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// What the worker double remembers, keyed by owner.
#[derive(Default)]
struct Fleet {
    sandboxes: BTreeMap<String, Vec<Value>>,
    templates: BTreeMap<String, Vec<Value>>,
    next: u32,
}
type Worker = Arc<Mutex<Fleet>>;

async fn worker_call(
    State(fleet): State<Worker>,
    method: Method,
    headers: HeaderMap,
    Path(path): Path<String>,
    body: String,
) -> (StatusCode, String) {
    if headers.get(header::AUTHORIZATION).and_then(|value| value.to_str().ok()) != Some("Bearer worker-token") {
        return (StatusCode::UNAUTHORIZED, String::new());
    }
    let parts: Vec<&str> = path.split('/').collect();
    let (owner, kind, key, action) = (parts[0].to_owned(), parts[1], parts.get(2).copied(), parts.get(3).copied());
    if let (Some(key), Some(action)) = (key, action) {
        let Some(run) =
            fleet.lock().unwrap().sandboxes.get(&owner).and_then(|runs| runs.iter().find(|r| r["id"] == key).cloned())
        else {
            return (StatusCode::NOT_FOUND, String::new());
        };
        let input: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
        return match (method, action) {
            (Method::POST, "sql") => match input["sql"].as_str().unwrap_or_default() {
                sql if sql.contains("missing") => (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    json!({ "error": "relation \"missing\" does not exist", "sqlstate": "42P01", "detail": null, "hint": null, "position": "15" }).to_string(),
                ),
                // The schema query: one row, one JSON cell.
                sql if sql.contains("json_build_object") => (
                    StatusCode::OK,
                    json!({ "status": "SELECT 1", "columns": ["json_build_object"], "truncated": false,
                            "rows": [[json!({ "tables": [{ "schema": "public", "name": "orders", "rows": 2 }], "views": [] }).to_string()]] })
                    .to_string(),
                ),
                _ => (
                    StatusCode::OK,
                    json!({ "status": "SELECT 1", "columns": ["id"], "rows": [["1"]], "truncated": false }).to_string(),
                ),
            },
            (Method::POST, "snapshot") => {
                let template = json!({ "name": input["name"], "version": run["version"] });
                let mut fleet = fleet.lock().unwrap();
                let templates = fleet.templates.entry(owner).or_default();
                templates.retain(|existing| existing["name"] != input["name"]);
                templates.push(template.clone());
                (StatusCode::OK, template.to_string())
            }
            _ => (StatusCode::BAD_REQUEST, String::new()),
        };
    }
    let mut fleet = fleet.lock().unwrap();
    let reply = |value: Value| (StatusCode::OK, value.to_string());
    match (method, kind, key) {
        (Method::GET, "sandboxes", None) => {
            reply(json!({ "sandboxes": fleet.sandboxes.get(&owner).cloned().unwrap_or_default() }))
        }
        (Method::GET, "sandboxes", Some(key)) => {
            match fleet.sandboxes.get(&owner).and_then(|runs| runs.iter().find(|run| run["id"] == key)) {
                Some(run) => reply(run.clone()),
                None => (StatusCode::NOT_FOUND, String::new()),
            }
        }
        (Method::GET, "templates", None) => {
            reply(json!({ "templates": fleet.templates.get(&owner).cloned().unwrap_or_default() }))
        }
        (Method::POST, "sandboxes", None) => {
            let input: Value = serde_json::from_str(&body).unwrap();
            if fleet.sandboxes.get(&owner).map_or(0, Vec::len) >= 3 {
                return (StatusCode::TOO_MANY_REQUESTS, String::new());
            }
            fleet.next += 1;
            let id = uuid::Uuid::from_u128(u128::from(fleet.next)).to_string();
            let version = input["version"].as_u64().unwrap_or(16);
            fleet
                .sandboxes
                .entry(owner)
                .or_default()
                .push(json!({ "id": id, "version": version, "expires_at": 2_000_000_000, "label": input["label"], "template": input["template"] }));
            reply(json!({
                "id": id, "version": version, "expires_at": 2_000_000_000, "password": "one-time-secret",
                "label": input["label"], "template": input["template"],
                "user": "tester", "database": "postgres", "connect_path": format!("/api/v1/sandboxes/{id}/connect"),
            }))
        }
        (Method::POST, "templates", None) => {
            let input: Value = serde_json::from_str(&body).unwrap();
            let templates = fleet.templates.entry(owner).or_default();
            if templates.iter().any(|template| template["name"] == input["name"]) {
                return (StatusCode::CONFLICT, String::new());
            }
            let template = json!({ "name": input["name"], "version": input["version"].as_u64().unwrap_or(16) });
            templates.push(template.clone());
            reply(template)
        }
        (Method::DELETE, kind, Some(key)) => {
            let (list, field) =
                if kind == "sandboxes" { (&mut fleet.sandboxes, "id") } else { (&mut fleet.templates, "name") };
            let items = list.entry(owner).or_default();
            let before = items.len();
            items.retain(|item| item[field] != key);
            if items.len() == before {
                return (StatusCode::NOT_FOUND, String::new());
            }
            reply(json!({ "deleted": true }))
        }
        _ => (StatusCode::BAD_REQUEST, String::new()),
    }
}

/// Start the double on a free port and return its base URL.
pub fn double() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let listener = tokio::net::TcpListener::from_std(listener).unwrap();
    tokio::spawn(async move {
        let router = Router::new().route("/{*path}", axum::routing::any(worker_call)).with_state(Worker::default());
        axum::serve(listener, router).await.unwrap();
    });
    format!("http://{address}")
}
