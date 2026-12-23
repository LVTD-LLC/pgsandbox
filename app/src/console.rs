//! The signed-in product pages: Databases (`/dashboard`), Templates and
//! Connect. Each form runs the same operation as its API endpoint and MCP
//! tool (`api::managed`), so the three never disagree.
use crate::api::{ApiError, managed};
use crate::views::{self, Page};
use crate::{AppError, SharedState, routes::html};
use app_auth::{CurrentUser, User};
use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

pub const MAX_SANDBOXES: usize = 3;
pub const MAX_TEMPLATES: usize = 5;
pub const MAX_TTL: i64 = 10800;
/// Largest SQL the web form accepts; the request body limit is 64 KiB. Bigger files go through the API.
pub const WEB_SQL_MAX: usize = 48 * 1024;
/// PostgreSQL majors the worker has images for; 16 is the default.
pub const VERSIONS: [u8; 6] = [13, 14, 15, 16, 17, 18];
pub const EXTENSIONS: [&str; 6] = ["pgcrypto", "uuid-ossp", "hstore", "citext", "pg_trgm", "btree_gist"];

pub struct Sandbox {
    pub id: String,
    pub version: u64,
    /// Seconds until the database deletes itself.
    pub remaining: i64,
}

pub struct Template {
    pub name: String,
    pub version: u64,
}

/// The password and address of a database that was just started. Shown once.
pub struct Created {
    pub id: String,
    pub version: u64,
    pub user: String,
    pub database: String,
    pub password: String,
    pub remaining: i64,
}

/// What a page shows above its content after an action.
#[derive(Default)]
pub struct Flash {
    pub notice: Option<String>,
    pub error: Option<String>,
}

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

fn sandboxes(listing: &Value) -> Vec<Sandbox> {
    let mut list: Vec<Sandbox> = listing["sandboxes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            Some(Sandbox {
                id: item["id"].as_str()?.to_owned(),
                version: item["version"].as_u64()?,
                remaining: (item["expires_at"].as_i64()? - now()).max(0),
            })
        })
        .collect();
    list.sort_by_key(|sandbox| sandbox.remaining);
    list
}

fn templates(listing: &Value) -> Vec<Template> {
    let mut list: Vec<Template> = listing["templates"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            Some(Template { name: item["name"].as_str()?.to_owned(), version: item["version"].as_u64()? })
        })
        .collect();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    list
}

/// The sentence a person reads when an operation is refused.
fn message(error: ApiError) -> Result<String, AppError> {
    match error {
        ApiError::Status(StatusCode::SERVICE_UNAVAILABLE, _) => {
            Ok("The database service is not reachable right now. Nothing was changed; try again in a minute.".into())
        }
        ApiError::Status(StatusCode::TOO_MANY_REQUESTS, _) => {
            Ok("You have reached a limit, or the service is busy. Delete a database or template you no longer need, then try again.".into())
        }
        ApiError::Status(_, message) => Ok(message),
        ApiError::Internal(error) => Err(AppError::Internal(error)),
    }
}

#[derive(Default, Deserialize)]
pub struct Notice {
    deleted: Option<String>,
    built: Option<String>,
}

async fn databases_page(
    state: &SharedState,
    user: &User,
    status: StatusCode,
    mut flash: Flash,
    created: Option<Created>,
) -> Result<Response, AppError> {
    let (running, saved) =
        tokio::join!(managed::list_sandboxes(state, user.id), managed::list_templates(state, user.id));
    let (running, saved) = match (running, saved) {
        (Ok(running), Ok(saved)) => (sandboxes(&running), templates(&saved)),
        (Err(error), _) | (_, Err(error)) => {
            flash.error.get_or_insert(message(error)?);
            (Vec::new(), Vec::new())
        }
    };
    let body = views::console::databases(&running, &saved, &flash, created.as_ref());
    Ok(html(status, views::layout(state, Page { title: "Databases", path: "/dashboard", user: Some(user), body })))
}

pub async fn dashboard(
    State(state): State<SharedState>,
    CurrentUser(user): CurrentUser,
    Query(notice): Query<Notice>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    #[cfg(feature = "posthog")]
    crate::analytics::record_user(&user);
    // Every sign-in path lands here; an interrupted OAuth consent resumes first.
    if let Some(resume) = crate::oauth_server::resume(&headers, state.cfg.secure_cookies()) {
        return Ok(resume);
    }
    let flash = Flash { notice: notice.deleted.map(|_| "The database was deleted.".to_owned()), error: None };
    databases_page(&state, &user, StatusCode::OK, flash, None).await
}

/// Repeated fields (the extension checkboxes) arrive as several pairs with one name.
struct Fields(Vec<(String, String)>);
impl Fields {
    fn parse(body: &Bytes) -> Self {
        Self(app_auth::oauth_server::form_pairs(body))
    }
    fn get(&self, name: &str) -> &str {
        self.0.iter().find(|(key, _)| key == name).map_or("", |(_, value)| value.trim())
    }
    fn all(&self, name: &str) -> Vec<String> {
        self.0.iter().filter(|(key, value)| key == name && !value.is_empty()).map(|(_, value)| value.clone()).collect()
    }
    fn version(&self) -> Option<u8> {
        self.get("version").parse().ok()
    }
}

pub async fn dashboard_submit(
    State(state): State<SharedState>,
    CurrentUser(user): CurrentUser,
    body: Bytes,
) -> Result<Response, AppError> {
    let fields = Fields::parse(&body);
    let refused = |text: String| Flash { notice: None, error: Some(text) };
    match fields.get("action") {
        "delete" => {
            let Ok(id) = Uuid::parse_str(fields.get("id")) else {
                return databases_page(
                    &state,
                    &user,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    refused("That database no longer exists.".into()),
                    None,
                )
                .await;
            };
            match managed::delete_sandbox(&state, user.id, id).await {
                Ok(_) => Ok(Redirect::to("/dashboard?deleted=1").into_response()),
                Err(ApiError::Status(StatusCode::NOT_FOUND, _)) => {
                    Ok(Redirect::to("/dashboard?deleted=1").into_response())
                }
                Err(error) => {
                    databases_page(&state, &user, StatusCode::UNPROCESSABLE_ENTITY, refused(message(error)?), None)
                        .await
                }
            }
        }
        "create" => {
            let template = fields.get("template");
            let from_template = !template.is_empty();
            let minutes: u32 = fields.get("minutes").parse().unwrap_or(180);
            let input = managed::Sandbox::new(
                from_template.then(|| template.to_owned()),
                if from_template { None } else { fields.version() },
                if from_template { Vec::new() } else { fields.all("extensions") },
                Some(minutes.clamp(1, 180) * 60),
            );
            match managed::create_sandbox(&state, &user, &input).await {
                Ok(created) => {
                    let text = |key: &str| created[key].as_str().unwrap_or_default().to_owned();
                    let created = Created {
                        id: text("id"),
                        version: created["version"].as_u64().unwrap_or_default(),
                        user: text("user"),
                        database: text("database"),
                        password: text("password"),
                        remaining: (created["expires_at"].as_i64().unwrap_or_default() - now()).max(0),
                    };
                    databases_page(&state, &user, StatusCode::OK, Flash::default(), Some(created)).await
                }
                Err(error) => {
                    databases_page(&state, &user, StatusCode::UNPROCESSABLE_ENTITY, refused(message(error)?), None)
                        .await
                }
            }
        }
        _ => Ok(Redirect::to("/dashboard").into_response()),
    }
}

async fn templates_page(
    state: &SharedState,
    user: &User,
    status: StatusCode,
    mut flash: Flash,
    draft: &views::console::Draft<'_>,
) -> Result<Response, AppError> {
    let saved = match managed::list_templates(state, user.id).await {
        Ok(saved) => templates(&saved),
        Err(error) => {
            flash.error.get_or_insert(message(error)?);
            Vec::new()
        }
    };
    let body = views::console::templates(&saved, &flash, draft);
    Ok(html(status, views::layout(state, Page { title: "Templates", path: "/templates", user: Some(user), body })))
}

pub async fn templates_get(
    State(state): State<SharedState>,
    CurrentUser(user): CurrentUser,
    Query(notice): Query<Notice>,
) -> Result<Response, AppError> {
    let notice = match (notice.built, notice.deleted) {
        (Some(name), _) if name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') => {
            Some(format!("Template {name} is ready. Start a database from it on the Databases page."))
        }
        (_, Some(_)) => Some("The template was deleted.".to_owned()),
        _ => None,
    };
    templates_page(&state, &user, StatusCode::OK, Flash { notice, error: None }, &Default::default()).await
}

pub async fn templates_submit(
    State(state): State<SharedState>,
    CurrentUser(user): CurrentUser,
    body: Bytes,
) -> Result<Response, AppError> {
    let fields = Fields::parse(&body);
    match fields.get("action") {
        "delete" => match managed::delete_template(&state, user.id, fields.get("name")).await {
            Ok(_) | Err(ApiError::Status(StatusCode::NOT_FOUND, _)) => {
                Ok(Redirect::to("/templates?deleted=1").into_response())
            }
            Err(error) => {
                let flash = Flash { notice: None, error: Some(message(error)?) };
                templates_page(&state, &user, StatusCode::UNPROCESSABLE_ENTITY, flash, &Default::default()).await
            }
        },
        "build" => {
            let extensions = fields.all("extensions");
            let sql = fields.0.iter().find(|(key, _)| key == "sql").map_or("", |(_, value)| value.as_str());
            let draft = views::console::Draft {
                name: fields.get("name"),
                version: fields.version(),
                extensions: &extensions,
                sql,
            };
            let refuse = |text: String| Flash { notice: None, error: Some(text) };
            if sql.len() > WEB_SQL_MAX {
                let text = "That SQL is larger than this form accepts (48 KB). Send bigger files through the API.";
                return templates_page(&state, &user, StatusCode::UNPROCESSABLE_ENTITY, refuse(text.into()), &draft)
                    .await;
            }
            let input =
                managed::Template::new(draft.name.to_owned(), sql.to_owned(), draft.version, extensions.clone());
            match managed::build_template(&state, user.id, &input).await {
                Ok(_) => Ok(Redirect::to(&format!("/templates?built={}", draft.name)).into_response()),
                Err(error) => {
                    let text = match error {
                        ApiError::Status(StatusCode::BAD_REQUEST, _) => "Check the name: a lowercase letter, then lowercase letters, digits, hyphens or underscores, up to 48 characters.".to_owned(),
                        ApiError::Status(StatusCode::CONFLICT, _) => "A template with that name already exists. Templates cannot be changed, so pick a new name such as orders-v2.".to_owned(),
                        ApiError::Status(StatusCode::UNPROCESSABLE_ENTITY, _) => "The SQL failed or took longer than 12 seconds. Nothing was saved.".to_owned(),
                        other => message(other)?,
                    };
                    templates_page(&state, &user, StatusCode::UNPROCESSABLE_ENTITY, refuse(text), &draft).await
                }
            }
        }
        _ => Ok(Redirect::to("/templates").into_response()),
    }
}

pub async fn connect(State(state): State<SharedState>, CurrentUser(user): CurrentUser) -> Result<Response, AppError> {
    let keys = crate::api_keys::list_for_user(&state.pool, user.id).await?.len();
    let body = maud::html! {
        (views::console::connect(state.cfg.site_url.trim_end_matches('/'), keys))
        script defer src=(state.asset_url("copy.js")) {}
    };
    Ok(html(
        StatusCode::OK,
        views::layout(&state, Page { title: "Connect", path: "/connect", user: Some(&user), body }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn listings_are_parsed_sorted_and_tolerate_surprises() {
        let soon = now() + 60;
        let listing = json!({ "sandboxes": [
            { "id": "b", "version": 17, "expires_at": soon + 600 },
            { "id": "a", "version": 16, "expires_at": soon },
            { "id": "gone", "version": 16, "expires_at": 5 },
            { "version": 16 },
        ] });
        let list = sandboxes(&listing);
        assert_eq!(list.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["gone", "a", "b"]);
        assert_eq!(list[0].remaining, 0);
        assert!(sandboxes(&json!({})).is_empty() && sandboxes(&json!({ "sandboxes": "no" })).is_empty());
        let saved =
            templates(&json!({ "templates": [{ "name": "z", "version": 18 }, { "name": "a", "version": 16 }] }));
        assert_eq!(saved.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["a", "z"]);
    }

    #[test]
    fn repeated_form_fields_are_collected() {
        let fields =
            Fields::parse(&Bytes::from_static(b"extensions=citext&name=+a+&extensions=&extensions=hstore&version=17"));
        assert_eq!(fields.all("extensions"), ["citext", "hstore"]);
        assert_eq!((fields.get("name"), fields.version(), fields.get("missing")), ("a", Some(17), ""));
    }
}
