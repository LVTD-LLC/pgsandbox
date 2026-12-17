//! Optional Cloudflare Turnstile on the email sign-up and sign-in forms, so bots
//! cannot make the app send verification email (the mail provider bills each
//! one) or guess passwords. Off when both variables are blank; partial
//! configuration fails startup. The check fails closed: no token, a rejected
//! token or an unreachable Cloudflare all refuse the form.
use serde::Deserialize;

/// The hidden form field the Turnstile widget fills in.
pub const FIELD: &str = "cf-turnstile-response";
/// Cloudflare documents tokens as at most 2048 characters.
const MAX_TOKEN_LEN: usize = 2048;
const SITEVERIFY: &str = "https://challenges.cloudflare.com/turnstile/v0/siteverify";
/// The browser script that renders every `.cf-turnstile` element on the page.
pub const SCRIPT: &str = "https://challenges.cloudflare.com/turnstile/v0/api.js";

pub struct Config {
    pub site_key: String,
    pub secret_key: String,
}

impl Config {
    /// `TURNSTILE_SITE_KEY` and `TURNSTILE_SECRET_KEY`, or `None` when both are blank.
    pub fn from_env() -> anyhow::Result<Option<Self>> {
        let get = |name| std::env::var(name).unwrap_or_default().trim().to_string();
        let (site_key, secret_key) = (get("TURNSTILE_SITE_KEY"), get("TURNSTILE_SECRET_KEY"));
        match (site_key.is_empty(), secret_key.is_empty()) {
            (true, true) => Ok(None),
            (false, false) => Ok(Some(Self { site_key, secret_key })),
            _ => anyhow::bail!(
                "Incomplete Turnstile configuration: set TURNSTILE_SITE_KEY and TURNSTILE_SECRET_KEY together, or leave both blank"
            ),
        }
    }
}

pub struct Client {
    http: reqwest::Client,
    endpoint: String,
    site_key: String,
    secret_key: String,
}

#[derive(Deserialize)]
struct Outcome {
    success: bool,
}

impl Client {
    pub fn new(config: Config) -> anyhow::Result<Self> {
        Self::with_endpoint(config, SITEVERIFY.to_string())
    }

    /// Dependency injection for local HTTP tests; production always uses Cloudflare.
    pub fn with_endpoint(config: Config, endpoint: String) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(5))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self { http, endpoint, site_key: config.site_key, secret_key: config.secret_key })
    }

    pub fn from_env() -> anyhow::Result<Option<Self>> {
        Config::from_env()?.map(Self::new).transpose()
    }

    /// The public key the widget renders with.
    pub fn site_key(&self) -> &str {
        &self.site_key
    }

    /// Whether Cloudflare accepts `token`. Tokens are single-use, so call this once per submission.
    pub async fn verify(&self, token: &str) -> bool {
        if token.is_empty() || token.len() > MAX_TOKEN_LEN {
            return false;
        }
        let response = self
            .http
            .post(&self.endpoint)
            .form(&[("secret", self.secret_key.as_str()), ("response", token)])
            .send()
            .await;
        // Never log the secret, the token, the provider body or reqwest errors (they carry the URL).
        let outcome = match response {
            Ok(response) if response.status().is_success() => {
                response.text().await.ok().and_then(|body| serde_json::from_str::<Outcome>(&body).ok())
            }
            Ok(response) => {
                tracing::warn!(status = response.status().as_u16(), "Turnstile siteverify refused the request");
                None
            }
            Err(_) => {
                tracing::warn!("Turnstile siteverify was unreachable");
                None
            }
        };
        outcome.is_some_and(|outcome| outcome.success)
    }
}
