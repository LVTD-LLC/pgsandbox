# Copilot instructions

PGSandbox is a server-rendered web app in Rust: Axum for HTTP, Maud for HTML,
Postgres through sqlx, deployed as one binary. `AGENTS.md` at the repository
root is the full operating manual; read it before making changes.

## Build and test

```bash
docker compose up -d                   # Postgres 18 on :5433
cp .env.example .env
SQLX_OFFLINE=true cargo check --workspace --all-targets
cargo test --workspace                 # needs DATABASE_URL
bash scripts/check-fast.sh             # format, browser tests, offline Clippy
```

## Always

- Write SQL with `sqlx::query!` or `query_as!`. After changing a query or a
  migration, run `cargo sqlx prepare --workspace` and commit `.sqlx/`.
- Add schema changes as a new file in `migrations/`. Never edit an existing one.
- Return `Result<_, AppError>` from handlers.
- Write HTML as Maud templates in `app/src/views/`, styled with the CSS
  variables described in `DESIGN.md`.
- Ship a test with every change, in `app/tests/app.rs` or a unit test.
- Keep product code in `app/`. `crates/core` and `crates/auth` are shared infrastructure.

## Never

- Add a JavaScript build step, a CSS framework or a front-end framework.
- Add a dependency when `std` or a crate already in the tree will do.
- Commit secrets, or log passwords, codes, tokens or keys.
- Do per-request work that could be done once at startup.

## More context

- `PRODUCT.md`: who the product is for. `VISION.md`: direction and non-goals.
- `TECH.md`: stack and constraints. `STRUCTURE.md`: where code goes.
- `DESIGN.md`: interface rules. `ANALYTICS.md`: events and privacy boundaries.
