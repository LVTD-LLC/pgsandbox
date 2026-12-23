//! Brute-force protection for the secrets people choose or type: passwords
//! and two-factor codes. Failures are counted in Postgres
//! (`app_core::rate_limit`), so the limits hold across replicas and restarts,
//! and are checked *before* the password hash is computed, so a locked-out
//! guesser costs one indexed query instead of an Argon2 run.
//!
//! Password sign-in has three overlapping limits:
//!
//! - [`SIGN_IN_ACCOUNT_IP`]: one address guessing one account. Tight, and
//!   cleared by a successful sign-in from that address.
//! - [`SIGN_IN_ACCOUNT`]: one account guessed from many addresses. Looser,
//!   because anyone can trip it for someone else; it stops a botnet from
//!   trying more than a few hundred passwords a day against one person.
//!   Passkeys and provider sign-in are not counted against it, so a targeted
//!   user still has a way in.
//! - [`SIGN_IN_IP`]: one address trying many accounts (credential stuffing).
//!
//! Unknown emails count exactly like known ones, so a lockout says nothing
//! about whether an account exists. Two-factor codes are limited per account
//! by [`TWO_FACTOR_ACCOUNT`] across challenges (see `two_factor`), on top of
//! the five attempts each challenge allows.

use crate::users::{self, User};
use app_core::Pool;
use app_core::rate_limit::{self, ClientIp, Key, Rule};
use std::time::Duration;

pub static SIGN_IN_ACCOUNT_IP: Rule = Rule { name: "sign_in_account_ip", limit: 5, window_seconds: 15 * 60 };
pub static SIGN_IN_ACCOUNT: Rule = Rule { name: "sign_in_account", limit: 20, window_seconds: 60 * 60 };
pub static SIGN_IN_IP: Rule = Rule { name: "sign_in_ip", limit: 50, window_seconds: 60 * 60 };
pub static TWO_FACTOR_ACCOUNT: Rule = Rule { name: "two_factor_account", limit: 10, window_seconds: 60 * 60 };

/// How a password sign-in attempt ended.
#[derive(Debug)]
pub enum SignIn {
    Success(User),
    /// Wrong email or password; the failure was counted.
    Failed,
    /// Too many recent failures; the password was not checked. Retry after this long.
    Limited(Duration),
}

/// What sign-in limits count an email by: its normalized form when it has
/// one, so `A@Example.com ` and `a@example.com` share a counter.
fn account(email: &str) -> String {
    users::normalize_email(email).unwrap_or_else(|| email.trim().to_lowercase())
}

/// The counters a sign-in attempt from `ip` for `email` touches, most
/// specific first. Without a known address only the account limit applies.
fn sign_in_keys(ip: ClientIp, email: &str) -> Vec<Key> {
    let account = account(email);
    match ip.key() {
        Some(ip) => {
            vec![SIGN_IN_ACCOUNT_IP.key(&[&account, &ip]), SIGN_IN_ACCOUNT.key(&[&account]), SIGN_IN_IP.key(&[&ip])]
        }
        None => vec![SIGN_IN_ACCOUNT.key(&[&account])],
    }
}

/// Check the limits, then the password. Every password form that signs a
/// visitor in goes through here instead of `users::verify_credentials`.
pub async fn sign_in(pool: &Pool, ip: ClientIp, email: &str, password: String) -> anyhow::Result<SignIn> {
    let keys = sign_in_keys(ip, email);
    if let Some(wait) = rate_limit::blocked(pool, &keys).await? {
        tracing::warn!(target: crate::LOG_TARGET, "password sign-in refused: too many recent failures");
        return Ok(SignIn::Limited(wait));
    }
    match users::verify_credentials(pool, email, password).await? {
        Some(user) => {
            // Only this address's counter: a success must not wipe out a
            // distributed attack's progress against the same account.
            let own = keys.iter().filter(|k| std::ptr::eq(k.rule(), &SIGN_IN_ACCOUNT_IP)).cloned().collect::<Vec<_>>();
            rate_limit::reset(pool, &own).await?;
            Ok(SignIn::Success(user))
        }
        None => {
            rate_limit::record(pool, &keys).await?;
            Ok(SignIn::Failed)
        }
    }
}

/// The two-factor counter for one account.
pub(crate) fn two_factor_key(user_id: uuid::Uuid) -> Key {
    TWO_FACTOR_ACCOUNT.key(&[&user_id.to_string()])
}

/// "about N minutes", for telling a locked-out person when to come back.
pub fn wait_message(wait: Duration) -> String {
    let minutes = wait.as_secs().div_ceil(60).max(1);
    if minutes == 1 { "about a minute".into() } else { format!("about {minutes} minutes") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_in_keys_share_a_counter_per_normalized_email() {
        let ip = ClientIp(Some("192.0.2.1".parse().unwrap()));
        let a = sign_in_keys(ip, " A@Example.com ");
        let b = sign_in_keys(ip, "a@example.com");
        assert_eq!(a.len(), 3);
        assert_eq!(format!("{a:?}"), format!("{b:?}"));
        let other_ip = sign_in_keys(ClientIp(Some("192.0.2.2".parse().unwrap())), "a@example.com");
        // Same account counter, different address counters.
        assert_eq!(format!("{:?}", a[1]), format!("{:?}", other_ip[1]));
        assert_ne!(format!("{:?}", a[0]), format!("{:?}", other_ip[0]));
        assert_ne!(format!("{:?}", a[2]), format!("{:?}", other_ip[2]));
        // No address: the account limit alone.
        let unknown = sign_in_keys(ClientIp(None), "a@example.com");
        assert_eq!(unknown.len(), 1);
        assert!(std::ptr::eq(unknown[0].rule(), &SIGN_IN_ACCOUNT));
    }

    #[test]
    fn wait_messages_round_up_to_minutes() {
        assert_eq!(wait_message(Duration::from_secs(1)), "about a minute");
        assert_eq!(wait_message(Duration::from_secs(60)), "about a minute");
        assert_eq!(wait_message(Duration::from_secs(61)), "about 2 minutes");
        assert_eq!(wait_message(Duration::from_secs(15 * 60)), "about 15 minutes");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn sign_in_locks_one_address_out_of_one_account(pool: Pool) {
        users::sign_up(&pool, "ann@example.com", "correct-horse".into()).await.unwrap();
        let attacker = ClientIp(Some("198.51.100.7".parse().unwrap()));
        let owner = ClientIp(Some("192.0.2.1".parse().unwrap()));
        for _ in 0..SIGN_IN_ACCOUNT_IP.limit {
            assert!(matches!(
                sign_in(&pool, attacker, "ann@example.com", "wrong".into()).await.unwrap(),
                SignIn::Failed
            ));
        }
        // The right password no longer helps from that address, whatever the email's case.
        match sign_in(&pool, attacker, "ANN@example.com", "correct-horse".into()).await.unwrap() {
            SignIn::Limited(wait) => assert!(wait <= Duration::from_secs(15 * 60) && wait > Duration::ZERO),
            other => panic!("{other:?}"),
        }
        // The owner, elsewhere, signs in; that clears only the owner's own counter.
        assert!(matches!(
            sign_in(&pool, owner, "ann@example.com", "correct-horse".into()).await.unwrap(),
            SignIn::Success(_)
        ));
        assert!(matches!(
            sign_in(&pool, attacker, "ann@example.com", "correct-horse".into()).await.unwrap(),
            SignIn::Limited(_)
        ));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn sign_in_limits_accounts_and_addresses_alike_for_unknown_emails(pool: Pool) {
        users::sign_up(&pool, "bob@example.com", "correct-horse".into()).await.unwrap();
        // Many addresses against one account: the account limit holds.
        for n in 0..SIGN_IN_ACCOUNT.limit {
            let ip = ClientIp(Some(std::net::IpAddr::V4(std::net::Ipv4Addr::from(0x0a00_0000 + n as u32))));
            assert!(matches!(sign_in(&pool, ip, "bob@example.com", "wrong".into()).await.unwrap(), SignIn::Failed));
        }
        let fresh = ClientIp(Some("203.0.113.200".parse().unwrap()));
        assert!(matches!(
            sign_in(&pool, fresh, "bob@example.com", "correct-horse".into()).await.unwrap(),
            SignIn::Limited(_)
        ));
        // One address against many accounts, none of which exist: the address limit holds,
        // and an email that does not exist is limited exactly like one that does.
        let stuffer = ClientIp(Some("198.51.100.99".parse().unwrap()));
        for n in 0..SIGN_IN_IP.limit {
            let email = format!("nobody{n}@example.com");
            assert!(matches!(sign_in(&pool, stuffer, &email, "guess".into()).await.unwrap(), SignIn::Failed));
        }
        assert!(matches!(
            sign_in(&pool, stuffer, "someone-new@example.com", "guess".into()).await.unwrap(),
            SignIn::Limited(_)
        ));
        // Ended windows are purged.
        assert_eq!(rate_limit::purge_expired(&pool).await.unwrap(), 0);
    }
}
