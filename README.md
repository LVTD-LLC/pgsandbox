<div align="center">

<img src="app/assets/favicon.svg" alt="" width="84" height="84">

# PGSandbox

Build a PostgreSQL template once, then give each test or agent a fresh database.

[Local runner and hosted CLI](RUNNER.md) · [Hosted service](https://pgsandbox.dev) · [Guides](app/content/blog)

This repository contains the command-line tools at the root, the Rust control
plane in `app/` and `crates/`, and the isolated database service in `worker/`.
Run untrusted database workloads on separate infrastructure, not on the web host.
The setup below is for the web application.

![Rust](https://img.shields.io/badge/Rust-stable-b7410e?style=flat-square&logo=rust&logoColor=white)
![Axum](https://img.shields.io/badge/Axum-HTTP-1c1917?style=flat-square)
![Maud](https://img.shields.io/badge/Maud-HTML-1c1917?style=flat-square)
![Postgres](https://img.shields.io/badge/Postgres-18-336791?style=flat-square&logo=postgresql&logoColor=white)
![One binary](https://img.shields.io/badge/deploys%20as-one%20binary-2f855a?style=flat-square)

[Quick start](#-quick-start) · [What's inside](#-whats-inside) · [How it fits together](#-how-it-fits-together) · [Deploy](#-deploy) · [Docs](#-documentation)

</div>

---

PGSandbox is a complete web application you can run in a minute and ship the
same day. Pages are rendered on the server, SQL is checked when you compile,
and the whole product deploys as a single small binary. There is no JavaScript
build step and nothing to assemble before you start on your own features.

## 🚀 Quick start

You need [Rust](https://rustup.rs) and [Docker](https://docs.docker.com/get-docker/).

```bash
docker compose up -d          # Postgres 18 on localhost:5433
cp .env.example .env
SQLX_OFFLINE=true cargo run   # http://localhost:3000
```

Open <http://localhost:3000>.

Sign up with any email address: with no mail provider configured, the six-character
verification code is printed in the terminal running `cargo run`.

> [!NOTE]
> The first build uses `SQLX_OFFLINE=true` because the new database has no
> tables yet; startup creates them. After that, plain `cargo run` is enough.

## ✨ What's inside

**The product**

- 🏠 A landing page, About, Contact, Terms and Privacy pages, ready for your words
- 🎨 Light and dark themes in hand-written CSS, no front-end framework
- 🔎 Search descriptions, link-preview cards for every public page, a sitemap and structured data
- ✍️ A Markdown blog with RSS
- 📚 Markdown documentation with navigation, plus `llms.txt` for AI readers

**Accounts**

- 🔐 Email sign-up with a verification code, sign-in, sign-out and server-side sessions
- 🗝️ Passkeys for passwordless sign-in
- 📱 Two-factor authentication with any authenticator app, and recovery codes
- ⚙️ Account settings: profile, appearance, password and account deletion
- 🛡️ An admin panel and an optional bot check on the sign-up form

**For builders**

- 🔌 A JSON API with personal API keys, an OpenAPI document and Swagger UI
- 🤖 An MCP server, so AI agents can use your product as tools
- 📬 Background jobs in Postgres, with retries and no extra infrastructure

**Quality, already set up**

- ✅ End-to-end tests that each run against their own fresh database
- 🧪 Continuous integration: formatting, Clippy, dependency checks and tests
- 🔬 On-demand mutation testing, fuzzing and branch coverage
- 🐳 A production Dockerfile with cached dependency layers

Everything above is ordinary code in this repository. Change it, extend it or delete it.

## 🧩 How it fits together

```mermaid
flowchart LR
    B([Browser]) --> R[Axum routes]
    R --> V[Maud views]
    R --> D[(Postgres)]
    R -. enqueue .-> J[Background jobs]
    J --> D
    V --> B
```

One process serves the pages, runs the migrations at startup and works through
the job queue. Postgres is the only thing it needs.

```
app/                 your product: routes, pages, styles, tests
  src/routes.rs        every URL and its handler
  src/views/           the HTML, written in Rust
  assets/              style.css, logo, favicon, social image
  content/             blog posts and docs, as Markdown
crates/core/         shared plumbing: config, database, jobs, storage
crates/auth/         users, sessions, passkeys, two-factor
migrations/          the database schema, one file per change
```

[STRUCTURE.md](STRUCTURE.md) has the full map and says where new code belongs.

## 🛠️ Everyday commands

| I want to… | Run |
| --- | --- |
| Start the app | `cargo run` |
| Run the tests | `cargo test --workspace` |
| Check my work quickly | `bash scripts/check-fast.sh` |
| Format the code | `cargo fmt --all` |
| Lint | `cargo clippy --workspace --all-targets -- -D warnings` |
| Refresh SQL metadata after changing a query | `cargo sqlx prepare --workspace` |
| Make an account an admin | `cargo run -- admin grant you@example.com`

## ⚙️ Configuration

Settings are environment variables. Locally they live in `.env`; copy
[`.env.example`](.env.example), which explains each one. The app starts with
the defaults, and every integration stays off until you give it credentials.

| To turn on | Set |
| --- | --- |
| Your public address and secure cookies | `SITE_URL` |
| Real email delivery | `MAILGUN_SENDING_KEY`, `MAILGUN_DOMAIN`, `MAIL_FROM`, `EMAIL_VERIFICATION_KEY`
| The sign-up bot check | `TURNSTILE_SITE_KEY`, `TURNSTILE_SECRET_KEY`

Secrets never belong in the repository. Keep them in `.env` locally and in
your host's settings in production.

## 🎨 Make it yours

1. **Say what you sell.** Rewrite the landing page in `app/src/views/pages.rs`
   and the headline constants in `app/src/views/mod.rs`.
2. **Use your brand.** Colours are the `--accent` variables at the top of
   `app/assets/style.css`. The logo is `app/assets/logo.svg` and the tab icon is
   `app/assets/favicon.svg`. [DESIGN.md](DESIGN.md) describes the visual language.
3. **Fill in the legal pages.** Company name, contact address and governing law
   are constants in `app/src/views/legal.rs`.
4. **Refresh the media kit.** Follow the commands in `app/og-image/build.cjs`.
5. **Describe your product for your AI tools.** See the next section.

## 🤖 Working with AI agents

This repository ships with steering files, so a coding agent starts with the
context a new teammate would need instead of guessing.

| File | What it tells an agent |
| --- | --- |
| [AGENTS.md](AGENTS.md) | The operating manual: rules, commands and what "done" means. Start here. |
| [PRODUCT.md](PRODUCT.md) | Who the product is for and what it must do well |
| [VISION.md](VISION.md) | Where it is heading, and what it should never become |
| [TECH.md](TECH.md) | The stack, the supported commands and the constraints |
| [STRUCTURE.md](STRUCTURE.md) | Where code, tests and content live |
| [DESIGN.md](DESIGN.md) | Colours, type, spacing and interface patterns |
| [ANALYTICS.md](ANALYTICS.md) | What is measured, how events are named and what is never collected |

Claude Code, Gemini CLI, GitHub Copilot and Cursor each find their own entry
file (`CLAUDE.md`, `GEMINI.md`, `.github/copilot-instructions.md`,
`.cursor/rules/`), and all of them point back to `AGENTS.md`.

`PRODUCT.md` and `VISION.md` are about *your* product. Any section still marked
as a placeholder is worth ten minutes of your time: agents make better
trade-offs when they know who they are building for.

## 🚢 Deploy

The app ships as one Docker image:

```bash
docker build -t pgsandbox .
docker run --env-file production.env -p 3000:3000 pgsandbox
```

Run it anywhere that runs containers and can reach a Postgres database. The
[Docker guide](app/content/docs/docker.md) covers the details.

Before going live, set `SITE_URL` to your real `https://` address.
Every response carries the deployed revision, and `/healthz` reports whether the app is up.

## 📖 Documentation

| Read | For |
| --- | --- |
| [The handbook](docs/handbook.md) | Every feature in depth: setup, behaviour and limits |
| [Guides](app/content/docs/) | Step-by-step setup for each integration, also served at `/docs` when docs are enabled |
| [Mutation testing](docs/mutation-testing.md) | How to measure whether the tests would catch a bug |
| [Fuzz testing](fuzz/README.md) | The fuzz targets and how to run them |

<details>
<summary><b>Pre-commit hooks</b> (optional, recommended)</summary>

```bash
uv tool install pre-commit
rustup component add rustfmt
pre-commit install
```

Git then checks staged changes for formatting, malformed JSON, TOML and YAML,
merge conflict markers and private keys.

</details>

<details>
<summary><b>Something not working?</b></summary>

- **The first build fails on SQL.** Use `SQLX_OFFLINE=true cargo run` once, so startup can create the tables.
- **The database connection is refused.** Check `docker compose ps`; Postgres listens on port 5433.
- **No verification email arrives.** Locally there is no mail provider: the code is in the terminal output.
- **The app refuses to start in production.** It will not run on an `https://` address without mail settings, so codes are never logged.
- **A query fails to compile after a schema change.** Run `cargo sqlx prepare --workspace` and commit `.sqlx/`.

</details>

## 📄 License

Commercial. See [LICENSE.md](LICENSE.md).
