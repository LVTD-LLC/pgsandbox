# Tech

The technical source of truth for PGSandbox: the stack, the commands that are
supported and the constraints every change must respect. The stack is a
deliberate choice; do not swap a piece of it to solve a local problem.

## Stack

| Layer | Choice | Notes |
| --- | --- | --- |
| Language | Rust, edition 2024 | Toolchain pinned in `rust-toolchain.toml`; `unsafe` is forbidden workspace-wide |
| HTTP | Axum 0.8 on Tokio | Tower middleware for timeouts, body limits and tracing |
| HTML | Maud | Templates are Rust, checked at compile time; output is escaped by default |
| Database | Postgres 18 through sqlx 0.9 | Queries checked at compile time; migrations embedded and run at startup |
| Styling | One hand-written `style.css` | No framework, no preprocessor |
| Browser code | A few small plain `.js` files | **No JavaScript build step, no npm install to run the app** |
| Assets | Embedded in the binary with rust-embed | Content-hashed URLs, immutable caching |
| Passwords | Argon2id | Hashed off the request threads |
| Background work | A durable job queue in Postgres | `crates/core/src/jobs`; no Redis, no broker |
| Content | Markdown with TOML front matter | Rendered once at startup
| Packaging | One static binary in a Docker image | `Dockerfile`, dependency layers cached with cargo-chef |

## What is switched on

Optional capabilities are Cargo features of the `app` crate. The default list
in `app/Cargo.toml` is the truth for this project; the source of a feature that
is off still ships, so turning one on later is a one-word change.

- `auth`: accounts, sessions, passkeys, two-factor, settings, admin panel
- `blog`: Markdown blog and RSS
- `docs`: Markdown documentation, `/llms.txt`
- `api`: JSON API at `/api/v1`, personal API keys, OpenAPI and Swagger UI
- `mcp`: MCP server at `/mcp`

Code behind a feature is gated with `#[cfg(feature = "...")]`. A change to a
gated module must keep the build working with the feature off.

## Commands

```bash
docker compose up -d                   # Postgres 18 on :5433
cp .env.example .env
SQLX_OFFLINE=true cargo run            # first run only: tables do not exist yet
cargo run                              # http://localhost:3000
cargo test --workspace                 # needs DATABASE_URL; each test gets a fresh database
bash scripts/check-fast.sh             # format, browser tests, offline Clippy
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo sqlx prepare --workspace         # after any SQL or migration change; commit .sqlx/
cargo deny check                       # after dependency changes
```

These are the supported commands. Do not introduce a task runner, a Makefile
or a second way to do one of them.

## External services

Every integration is off until its environment variables are set, and partial
configuration stops startup instead of half-working. `.env.example` documents
each variable.

| Service | Used for | Configured by |
| --- | --- | --- |
| Postgres | All application state, sessions and the job queue | `DATABASE_URL` |
| Mailgun (US) | Sign-up verification and transactional email | `MAILGUN_*`, `MAIL_FROM`, `EMAIL_VERIFICATION_KEY`
| Cloudflare Turnstile | Optional bot check on sign-up and sign-in | `TURNSTILE_*`
| IndexNow | Tells search engines when public pages change | `INDEXNOW_ENABLED` |

Tests never call a real service. Each integration has a local double; use it.

## Constraints

1. **Performance comes first.** No per-request work that could happen at
   startup or build time. No new network hop on the request path without the
   owner's agreement.
2. **All SQL goes through `sqlx::query!` or `query_as!`.** After changing a
   query or migration, regenerate `.sqlx/` and commit it; CI builds offline.
3. **Schema changes are new files in `migrations/`.** Never edit an applied one.
4. **No JavaScript build step.** Browser code is plain files in `app/assets/`.
5. **No new dependency without need.** Prefer `std` or a crate already in the
   tree; `cargo deny check` must pass.
6. **CPU-heavy work leaves the request threads** through `app_core::blocking::run`.
7. **No secrets in the repository.** New settings go in `Config` and `.env.example`.
8. **Provider code stays in `app/`.** `crates/core` and `crates/auth` know
   nothing about Stripe, Mailgun, PostHog or Sentry.

[AGENTS.md](AGENTS.md) has the complete rules and the checklist for "done".
[STRUCTURE.md](STRUCTURE.md) says where each kind of code lives.
