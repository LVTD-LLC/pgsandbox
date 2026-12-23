//! Rate limiting, two ways:
//!
//! - [`layer`]: a per-client-IP token bucket in process memory for every
//!   state-changing request (anything but GET, HEAD and OPTIONS). It costs a
//!   mutex and a hash lookup, never a query, and answers `429` with
//!   `Retry-After` once a client runs dry. It also resolves the [`ClientIp`]
//!   that handlers read.
//! - [`Rule`]s: durable, fixed-window failure counters in Postgres (the
//!   `rate_limits` table) for brute-force protection that has to hold across
//!   replicas and restarts: wrong passwords, wrong two-factor codes. Keys are
//!   stored as SHA-256, never as emails or addresses.
//!
//! Configuration (read once at startup, see `.env.example`):
//! `RATE_LIMIT_PER_MINUTE` (default 120, `0` turns the in-memory limiter off)
//! and `CLIENT_IP_HEADER`, the header a trusted reverse proxy puts the
//! visitor's address in. Blank means the TCP peer address, which is right when
//! nothing sits in front of the app and wrong behind a proxy (every visitor
//! would share the proxy's address). Never set it when clients can reach the
//! app directly: they could then send any address they like.

use crate::Pool;
use axum::extract::{ConnectInfo, FromRequestParts, Request};
use axum::http::request::Parts;
use axum::http::{HeaderName, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Client addresses
// ---------------------------------------------------------------------------

/// The visitor's address as [`layer`] resolved it: from `CLIENT_IP_HEADER`
/// behind a proxy, from the socket otherwise. `None` when neither is known
/// (requests built in tests without `ConnectInfo`); per-address limits are
/// skipped then, per-account limits still apply.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClientIp(pub Option<IpAddr>);

impl ClientIp {
    /// The address as a rate-limit key. IPv6 is cut to its /64, the block one
    /// customer line usually gets, so rotating through it does not help.
    pub fn key(&self) -> Option<String> {
        self.0.map(|ip| match ip {
            IpAddr::V4(v4) => v4.to_string(),
            IpAddr::V6(v6) => {
                let s = v6.segments();
                format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
            }
        })
    }
}

impl<S: Send + Sync> FromRequestParts<S> for ClientIp {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(parts
            .extensions
            .get::<ClientIp>()
            .copied()
            .unwrap_or_else(|| ClientIp(parts.extensions.get::<ConnectInfo<SocketAddr>>().map(|info| info.0.ip()))))
    }
}

/// The client address of a request: the last value of `header` when it is
/// configured and parses (the one the nearest proxy wrote; earlier
/// `X-Forwarded-For` entries come from the client and prove nothing),
/// otherwise the socket's peer address.
pub fn client_ip(header: Option<&HeaderName>, request: &Request) -> ClientIp {
    let forwarded = header.and_then(|name| {
        let value = request.headers().get_all(name).iter().next_back()?.to_str().ok()?;
        let last = value.rsplit(',').next()?.trim();
        last.parse::<IpAddr>().ok().or_else(|| last.parse::<SocketAddr>().ok().map(|addr| addr.ip()))
    });
    ClientIp(forwarded.or_else(|| request.extensions().get::<ConnectInfo<SocketAddr>>().map(|info| info.0.ip())))
}

// ---------------------------------------------------------------------------
// The in-memory request limiter
// ---------------------------------------------------------------------------

/// Runtime configuration for [`layer`].
#[derive(Clone, Debug)]
pub struct Settings {
    /// State-changing requests per minute per client address; `0` disables.
    pub per_minute: u32,
    pub client_ip_header: Option<HeaderName>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { per_minute: DEFAULT_PER_MINUTE, client_ip_header: None }
    }
}

pub const DEFAULT_PER_MINUTE: u32 = 120;

impl Settings {
    pub fn from_env() -> anyhow::Result<Self> {
        let var = |name: &str| std::env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        let per_minute = match var("RATE_LIMIT_PER_MINUTE") {
            Some(v) => v.parse().map_err(|_| anyhow::anyhow!("RATE_LIMIT_PER_MINUTE must be a whole number"))?,
            None => DEFAULT_PER_MINUTE,
        };
        let client_ip_header = var("CLIENT_IP_HEADER")
            .map(|v| HeaderName::try_from(v).map_err(|_| anyhow::anyhow!("CLIENT_IP_HEADER must be a header name")))
            .transpose()?;
        Ok(Self { per_minute, client_ip_header })
    }
}

/// Addresses tracked at once. Past this, idle buckets are dropped; if every
/// bucket is busy, new addresses pass unmetered rather than growing memory.
const MAX_TRACKED: usize = 100_000;

/// One token bucket per client address: `per_minute` tokens, refilled evenly
/// over a minute, so short bursts pass and sustained floods do not.
pub struct Limiter {
    per_minute: u32,
    buckets: Mutex<HashMap<IpAddr, Bucket>>,
}

#[derive(Clone, Copy)]
struct Bucket {
    tokens: f64,
    updated: Instant,
}

impl Limiter {
    pub fn new(per_minute: u32) -> Self {
        Self { per_minute, buckets: Mutex::new(HashMap::new()) }
    }

    /// Take one token for `ip` at `now`. `Err` carries how long until the next one.
    pub fn check(&self, ip: IpAddr, now: Instant) -> Result<(), Duration> {
        if self.per_minute == 0 {
            return Ok(());
        }
        let ip = bucket_ip(ip);
        let capacity = f64::from(self.per_minute);
        let per_second = capacity / 60.0;
        let mut buckets = self.buckets.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if !buckets.contains_key(&ip) && buckets.len() >= MAX_TRACKED {
            // A bucket idle for a minute is full again: forgetting it changes nothing.
            buckets.retain(|_, b| now.saturating_duration_since(b.updated) < Duration::from_secs(60));
            if buckets.len() >= MAX_TRACKED {
                return Ok(());
            }
        }
        let bucket = buckets.entry(ip).or_insert(Bucket { tokens: capacity, updated: now });
        let elapsed = now.saturating_duration_since(bucket.updated).as_secs_f64();
        bucket.tokens = (bucket.tokens + elapsed * per_second).min(capacity);
        bucket.updated = now;
        if bucket.tokens >= 1.0 {
            bucket.tokens -= 1.0;
            Ok(())
        } else {
            Err(Duration::from_secs_f64((1.0 - bucket.tokens) / per_second))
        }
    }
}

/// IPv6 addresses share a bucket per /64 (see [`ClientIp::key`]).
fn bucket_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(_) => ip,
        IpAddr::V6(v6) => {
            let mut s = v6.segments();
            s[4..].fill(0);
            IpAddr::V6(s.into())
        }
    }
}

/// Middleware: resolve [`ClientIp`] for every request and meter
/// state-changing ones per address. Paths in `exempt` (signed webhooks from a
/// provider's servers) are never metered.
pub fn layer(
    settings: Settings,
    exempt: &'static [&'static str],
) -> impl Fn(Request, Next) -> crate::http::SameOriginFuture + Clone {
    let limiter = Arc::new(Limiter::new(settings.per_minute));
    let header = settings.client_ip_header.map(Arc::new);
    move |mut request, next| {
        let limiter = limiter.clone();
        let header = header.clone();
        Box::pin(async move {
            let ip = client_ip(header.as_deref(), &request);
            request.extensions_mut().insert(ip);
            let metered = !matches!(*request.method(), Method::GET | Method::HEAD | Method::OPTIONS)
                && !exempt.contains(&request.uri().path());
            if metered
                && let Some(addr) = ip.0
                && let Err(wait) = limiter.check(addr, Instant::now())
            {
                return too_many_requests(wait);
            }
            next.run(request).await
        })
    }
}

/// `429 Too Many Requests` with a whole-second `Retry-After`.
pub fn too_many_requests(wait: Duration) -> Response {
    let seconds = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
    let mut response =
        (StatusCode::TOO_MANY_REQUESTS, "Too many requests. Wait a moment and try again.").into_response();
    response.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from(seconds.max(1)));
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

// ---------------------------------------------------------------------------
// Durable failure counters
// ---------------------------------------------------------------------------

/// A brute-force rule: at most `limit` recorded failures per key in each
/// fixed `window_seconds` window. Windows are aligned to the Unix epoch in
/// the database's clock, so every replica agrees on them.
#[derive(Debug)]
pub struct Rule {
    /// Stable identifier, part of every stored bucket name.
    pub name: &'static str,
    pub limit: i32,
    pub window_seconds: i64,
}

/// A rule applied to one subject (an account, an address, or both).
#[derive(Clone, Debug)]
pub struct Key {
    rule: &'static Rule,
    bucket: String,
}

impl Rule {
    /// The bucket for `parts` (for example an email and an address). Only a
    /// SHA-256 of them is stored.
    pub fn key(&'static self, parts: &[&str]) -> Key {
        let mut hash = Sha256::new();
        for part in parts {
            hash.update((part.len() as u64).to_be_bytes());
            hash.update(part.as_bytes());
        }
        let digest: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        Key { rule: self, bucket: format!("{}:{digest}", self.name) }
    }
}

impl Key {
    pub fn rule(&self) -> &'static Rule {
        self.rule
    }
}

/// When any key has reached its limit in the current window, how long until
/// the longest of those windows ends. Check before doing the guarded work.
pub async fn blocked(pool: &Pool, keys: &[Key]) -> anyhow::Result<Option<Duration>> {
    if keys.is_empty() {
        return Ok(None);
    }
    let buckets: Vec<String> = keys.iter().map(|k| k.bucket.clone()).collect();
    let rows = sqlx::query!(
        r#"SELECT bucket, hits, ceil(extract(epoch FROM expires_at - now()))::int8 AS "seconds_left!"
           FROM rate_limits WHERE bucket = ANY($1) AND expires_at > now()"#,
        &buckets
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .iter()
        .filter(|row| keys.iter().any(|k| k.bucket == row.bucket && row.hits >= k.rule.limit))
        .map(|row| Duration::from_secs(row.seconds_left.max(1) as u64))
        .max())
}

/// Count one failure against every key.
pub async fn record(pool: &Pool, keys: &[Key]) -> anyhow::Result<()> {
    if keys.is_empty() {
        return Ok(());
    }
    let buckets: Vec<String> = keys.iter().map(|k| k.bucket.clone()).collect();
    let windows: Vec<f64> = keys.iter().map(|k| k.rule.window_seconds as f64).collect();
    sqlx::query!(
        r#"INSERT INTO rate_limits (bucket, window_start, expires_at)
           SELECT b, date_bin(make_interval(secs => s), now(), TIMESTAMPTZ 'epoch'),
                  date_bin(make_interval(secs => s), now(), TIMESTAMPTZ 'epoch') + make_interval(secs => s)
           FROM unnest($1::text[], $2::float8[]) AS t(b, s)
           ON CONFLICT (bucket, window_start) DO UPDATE SET hits = rate_limits.hits + 1"#,
        &buckets,
        &windows
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Forget the failures counted against these keys (after a success).
pub async fn reset(pool: &Pool, keys: &[Key]) -> anyhow::Result<()> {
    if keys.is_empty() {
        return Ok(());
    }
    let buckets: Vec<String> = keys.iter().map(|k| k.bucket.clone()).collect();
    sqlx::query!("DELETE FROM rate_limits WHERE bucket = ANY($1)", &buckets).execute(pool).await?;
    Ok(())
}

/// Delete windows that have ended. Returns how many rows went.
pub async fn purge_expired(pool: &Pool) -> anyhow::Result<u64> {
    Ok(sqlx::query!("DELETE FROM rate_limits WHERE expires_at <= now()").execute(pool).await?.rows_affected())
}

/// Hourly [`purge_expired`], for the worker role's cleanup tasks.
pub async fn cleanup_expired(pool: Pool) {
    let mut interval = tokio::time::interval(Duration::from_secs(60 * 60));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        interval.tick().await;
        match purge_expired(&pool).await {
            Ok(purged) if purged > 0 => tracing::info!(purged, "removed expired rate-limit windows"),
            Ok(_) => {}
            Err(error) => tracing::warn!(%error, "failed to remove expired rate-limit windows; will retry next tick"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;

    fn request(peer: &str, headers: &[(&str, &str)]) -> Request {
        let mut builder = axum::http::Request::builder().uri("/");
        for (name, value) in headers {
            builder = builder.header(*name, *value);
        }
        let mut request = builder.body(Body::empty()).unwrap();
        request.extensions_mut().insert(ConnectInfo(peer.parse::<SocketAddr>().unwrap()));
        request
    }

    #[test]
    fn client_ip_uses_the_peer_unless_a_proxy_header_is_configured() {
        let spoofed = request("10.0.0.1:5000", &[("x-forwarded-for", "1.2.3.4")]);
        assert_eq!(client_ip(None, &spoofed), ClientIp(Some("10.0.0.1".parse().unwrap())));

        let xff = HeaderName::from_static("x-forwarded-for");
        // Only the last hop, written by the trusted proxy, counts.
        let chain = request("10.0.0.1:5000", &[("x-forwarded-for", "6.6.6.6, 203.0.113.9")]);
        assert_eq!(client_ip(Some(&xff), &chain), ClientIp(Some("203.0.113.9".parse().unwrap())));
        let with_port = request("10.0.0.1:5000", &[("x-forwarded-for", "[2001:db8::1]:443")]);
        assert_eq!(client_ip(Some(&xff), &with_port), ClientIp(Some("2001:db8::1".parse().unwrap())));
        // Missing or garbage header: fall back to the socket.
        for headers in [&[][..], &[("x-forwarded-for", "not an address")][..]] {
            assert_eq!(client_ip(Some(&xff), &request("10.0.0.1:5000", headers)).0, Some("10.0.0.1".parse().unwrap()));
        }
    }

    #[test]
    fn client_ip_keys_group_ipv6_by_64() {
        let a = ClientIp(Some("2001:db8:1:2:aaaa::1".parse().unwrap()));
        let b = ClientIp(Some("2001:db8:1:2:ffff::9".parse().unwrap()));
        assert_eq!(a.key(), b.key());
        assert_eq!(a.key().unwrap(), "2001:db8:1:2::/64");
        assert_eq!(ClientIp(Some("192.0.2.7".parse().unwrap())).key().unwrap(), "192.0.2.7");
        assert_eq!(ClientIp(None).key(), None);
    }

    #[test]
    fn limiter_allows_a_burst_then_refills_over_the_minute() {
        let limiter = Limiter::new(3);
        let ip: IpAddr = "192.0.2.1".parse().unwrap();
        let start = Instant::now();
        for _ in 0..3 {
            assert!(limiter.check(ip, start).is_ok());
        }
        let wait = limiter.check(ip, start).unwrap_err();
        assert_eq!(wait.as_secs_f64().round(), 20.0, "{wait:?}");
        // Other addresses have their own bucket.
        assert!(limiter.check("192.0.2.2".parse().unwrap(), start).is_ok());
        // A third of a minute buys one request back, and only one.
        let later = start + Duration::from_secs(21);
        assert!(limiter.check(ip, later).is_ok());
        assert!(limiter.check(ip, later).is_err());
        // The same /64 shares a bucket.
        let v6 = Limiter::new(1);
        assert!(v6.check("2001:db8::1".parse().unwrap(), start).is_ok());
        assert!(v6.check("2001:db8::2".parse().unwrap(), start).is_err());
        // Zero disables metering.
        let off = Limiter::new(0);
        for _ in 0..10 {
            assert!(off.check(ip, start).is_ok());
        }
    }

    #[test]
    fn limiter_memory_is_bounded() {
        let limiter = Limiter::new(1);
        let start = Instant::now();
        for n in 0..MAX_TRACKED as u32 {
            limiter.check(IpAddr::V4(n.into()), start).unwrap();
        }
        // Full and all busy: a newcomer passes unmetered instead of growing the map.
        let newcomer = IpAddr::V4(u32::MAX.into());
        assert!(limiter.check(newcomer, start).is_ok());
        assert!(limiter.check(newcomer, start).is_ok());
        assert_eq!(limiter.buckets.lock().unwrap().len(), MAX_TRACKED);
        // A minute later the idle buckets are dropped and metering resumes.
        let later = start + Duration::from_secs(61);
        assert!(limiter.check(newcomer, later).is_ok());
        assert!(limiter.check(newcomer, later).is_err());
        assert_eq!(limiter.buckets.lock().unwrap().len(), 1);
    }

    #[test]
    fn rule_keys_hash_their_parts_without_ambiguity() {
        static RULE: Rule = Rule { name: "test", limit: 1, window_seconds: 60 };
        let key = RULE.key(&["a@example.com", "192.0.2.1"]);
        assert!(key.bucket.starts_with("test:"));
        assert_eq!(key.bucket.len(), "test:".len() + 64);
        assert!(!key.bucket.contains("example"));
        assert_eq!(key.bucket, RULE.key(&["a@example.com", "192.0.2.1"]).bucket);
        assert_ne!(RULE.key(&["ab", "c"]).bucket, RULE.key(&["a", "bc"]).bucket);
    }

    #[test]
    fn too_many_requests_rounds_retry_after_up() {
        let response = too_many_requests(Duration::from_millis(1500));
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers()[header::RETRY_AFTER], "2");
        assert_eq!(too_many_requests(Duration::ZERO).headers()[header::RETRY_AFTER], "1");
    }

    #[test]
    fn settings_default_and_parse() {
        let defaults = Settings::default();
        assert_eq!(defaults.per_minute, DEFAULT_PER_MINUTE);
        assert!(defaults.client_ip_header.is_none());
    }
}
