# Structure

A map of the PGSandbox repository and the rules for where new things go.
[AGENTS.md](AGENTS.md) lists individual source files; this file is about
boundaries and placement.

## Top level

```
app/                  the product: one crate, one binary
  src/                  Rust source: routes, handlers, domain modules
    views/              Maud templates, one module per area
  assets/               style.css, logo.svg, favicon.svg, og-image.png, small .js files
  content/blog/         Markdown posts
  content/docs/         Markdown guides
  og-image/             source for the default link-preview image
  tests/                end-to-end tests through the router, real Postgres
crates/core/          shared plumbing: Config, Pool, errors, middleware, jobs, storage, MCP protocol
crates/auth/          users, passwords, sessions, passkeys, two-factor, OAuth server
migrations/           numbered SQL files, embedded in the binary, run at startup
.sqlx/                generated query metadata; commit it, never edit it by hand
docs/                 the handbook and deeper engineering notes for people
fuzz/                 fuzz targets (their own Cargo workspace)
scripts/              check, coverage and fuzz scripts used locally and by CI
.github/workflows/    CI, the manual audit, and deployment when a host is configured
```

## Ownership boundaries

| Area | Owner | Rule |
| --- | --- | --- |
| `app/` | This product | Change freely. Product logic belongs here. |
| `crates/core`, `crates/auth` | Shared infrastructure | Upgraded in place by new releases of the starter. Keep product logic and provider names out, and keep changes small so upgrades stay easy. |
| `migrations/` | Append-only | Add `NNNN_name.sql`. Never edit or renumber an existing file. |
| `.sqlx/` | Generated | Produced by `cargo sqlx prepare --workspace`. |
| `Cargo.lock` | Generated | Changes only through Cargo. |
| `app/src/views/attribution.rs` | Provenance | Ships as generated. The footer link that uses it may be removed. |

## Where new code goes

| You are adding | Put it in |
| --- | --- |
| A page or endpoint | A handler in `app/src/routes.rs` (or the area's own module) and a view in `app/src/views/` |
| A new area of the product | Its own module `app/src/<area>.rs`, with views in `app/src/views/<area>.rs` and SQL kept inside the module |
| A table or column | A new file in `migrations/`, then regenerate `.sqlx/` |
| A setting | `Config` in `crates/core`, a documented line in `.env.example` |
| Work the user should not wait for | A job kind in `app/src/jobs.rs`, enqueued in the same transaction as the data it belongs to |
| A JSON endpoint | `app/src/api.rs`, registered with `routes!` so it appears in the OpenAPI document
| A tool for AI agents | `app/src/mcp.rs`
| A blog post | `app/content/blog/<slug>.md`
| A guide | `app/content/docs/<slug>.md`
| Styles | `app/assets/style.css`, using the variables in [DESIGN.md](DESIGN.md) |
| Browser behaviour | A small plain file in `app/assets/`, loaded only by the pages that need it |
| A test | `app/tests/app.rs` for behaviour through the router; a `#[cfg(test)]` module for pure logic |

## Naming and imports

- Modules, files and functions are `snake_case`; types are `PascalCase`. One
  area of the product is one module, named after what it is (`billing`, not `stripe_utils`).
- Inside `app/`, the shared crates are imported as `app_core` and `app_auth`.
  Binaries and integration tests import the product crate as `app`. Keep those
  aliases: they stay stable whatever the project is called.
- Handlers return `Result<_, AppError>`. Signed-in routes take `CurrentUser` as
  an argument; that is the whole authorization mechanism.
- Views take data and return `Markup`. They do not query the database.
- SQL lives in the module that owns the table, not in handlers or views.
- The product name in running code is `views::SITE_NAME`. Do not hard-code it.

## Folders to treat with care

- `.sqlx/` and `Cargo.lock`: regenerate, do not hand-edit.
- `migrations/`: applied files are history. A fix is a new migration.
- `crates/auth`: security-sensitive. Changes need tests for the failure cases.
- `.github/workflows/`: the checks gate deployment. Do not weaken or skip one to get a change through.
- `target/`, `mutants.out/`, `fuzz/target/`: build output, never committed.
