---
title: "Postgres MCP Pro Setup: Fix the pglast Install Error and Use Restricted Mode"
excerpt: "The published postgres-mcp 0.3.0 package no longer installs because a pinned dependency left PyPI. Three setups that still work, what restricted mode actually blocks, and which tools need extensions."
author: "PGSandbox Team"
status: "published"
publishedAt: "2026-12-17"
updatedAt: "2026-12-17T02:00:00Z"
tags: ["postgres", "mcp", "ai-agents", "developer-tools"]
category: "Engineering"
metaTitle: "Postgres MCP Pro Setup: pglast Error Fix and Restricted Mode"
metaDescription: "postgres-mcp 0.3.0 fails to install because pglast 7.2.0 left PyPI. Working setups, tested restricted-mode behavior, and extension requirements for Postgres MCP Pro."
canonicalUrl: "https://pgsandbox.dev/blog/postgres-mcp-pro-setup/"
heroImageUrl: ""
featured: false
sortOrder: 164
---
[Postgres MCP Pro](https://github.com/crystaldba/postgres-mcp) (the `postgres-mcp` package from Crystal DBA) is the Postgres MCP server people reach for when an agent needs index tuning, EXPLAIN review, and health checks. If you install it today with `uvx postgres-mcp` or `pipx install postgres-mcp`, the install fails before the server starts.

This guide covers why, three setups that work, and what restricted mode blocked when we tested it. We ran everything on December 17, 2026, against a throwaway local PostgreSQL 17.12 cluster with Python 3.12 and uv. It is a setup note, not a security review. PGSandbox is our product and a different kind of server; we say where it fits at the end.

## Why `uvx postgres-mcp` fails

The newest published release is still 0.3.0, from May 16, 2025, on both PyPI and GitHub. Every release from 0.1.1 through 0.3.0 pins `pglast==7.2.0`, the SQL parser it uses for restricted mode. That pglast version is no longer on PyPI; the oldest 7.x release available is 7.20. A resolver therefore cannot satisfy the pin:

```text
$ uvx --from postgres-mcp==0.3.0 postgres-mcp --help
error: No solution found when resolving tool dependencies
  Because there is no version of pglast==7.2.0 and postgres-mcp>=0.3.0
  depends on pglast==7.2.0, we can conclude that postgres-mcp>=0.3.0
  cannot be used.
```

The problem is tracked in [issue #237](https://github.com/crystaldba/postgres-mcp/issues/237). The repository's `main` branch now allows `pglast>=7.20,<8` and is actively maintained (latest push November 30, 2026), but no new release has been published, and a [0.4.0 version bump](https://github.com/crystaldba/postgres-mcp/pull/259) was still open when we checked. Until a release lands, a plain install keeps failing, and adding `--with pglast==7.21` does not help because the exact pin wins.

## Three setups that work

### 1. Install from a pinned commit on `main` (what we tested)

Point `uvx` at a specific commit rather than the moving branch:

```bash
uvx --python 3.12 \
  --from "git+https://github.com/crystaldba/postgres-mcp@03c9b31684c178dff0a4139811626411083cebf6" \
  postgres-mcp --help
```

That commit (November 29, 2026) installed and ran cleanly in our test. Pinning matters: `main` is unreleased code, and a commit SHA keeps your setup from changing under you. The client config looks like the upstream `uvx` example with the `--from` argument added:

```json
{
  "mcpServers": {
    "postgres": {
      "command": "uvx",
      "args": [
        "--python", "3.12",
        "--from", "git+https://github.com/crystaldba/postgres-mcp@03c9b31684c178dff0a4139811626411083cebf6",
        "postgres-mcp",
        "--access-mode=restricted"
      ],
      "env": {
        "DATABASE_URI": "postgresql://readonly_user:password@localhost:5432/appdb"
      }
    }
  }
}
```

The package needs Python 3.12 or newer. An upstream issue reports that `main` fails to install on Python 3.14, so we pinned 3.12.

### 2. Keep the 0.3.0 release and override pglast

If you want the published release, a small uv project can override the broken pin. This is the workaround posted in issue #237, and it worked for us:

```toml
# pyproject.toml
[project]
name = "postgres-mcp-tooling"
version = "0.0.0"
requires-python = ">=3.12,<3.14"
dependencies = ["postgres-mcp==0.3.0", "mcp<2"]

[tool.uv]
package = false
override-dependencies = ["pglast==7.21"]
```

```bash
uv lock
uv run --locked postgres-mcp --access-mode=restricted
```

The `mcp<2` bound keeps the MCP SDK on the major version the 0.3.0 code was written for.

### 3. Docker image

The README recommends Docker, and the published `crystaldba/postgres-mcp` image bundles its own dependencies, so the missing pglast version does not affect it. The `latest` tag on Docker Hub is the same 0.3.0 build from May 16, 2025. We did not run the Docker image in this test.

### The README describes more than 0.3.0 ships

The README on `main` documents a Streamable HTTP transport and an `--allowed-hosts` option. The 0.3.0 release does not have them: its `--help` offers only `--transport {stdio,sse}` and no `--allowed-hosts`. The pinned `main` commit has both. Both builds also report themselves as version 0.3.0, so check `--help` rather than the version number when a documented flag is missing. Neither HTTP transport has authentication; keep it on loopback, as the README warns.

## What restricted mode blocked in our test

Postgres MCP Pro has two access modes. Restricted mode parses each statement with pglast and allows only read-only statements and an allowlist of functions, and runs queries with a 30-second timeout. Unrestricted mode runs whatever SQL it receives. We sent the same statements to `execute_sql` in each mode over a real MCP stdio session, using a local superuser on a disposable cluster, with the destructive statement last:

| Statement | Restricted | Unrestricted |
|---|---|---|
| `SELECT count(*) FROM orders` | Ran, returned 20000 | Ran |
| `INSERT INTO orders ...` | Rejected: "Error validating query" | Ran |
| `CREATE INDEX ON orders(customer_id)` | Rejected | Ran |
| `ROLLBACK; DROP TABLE orders` | Rejected | Ran, and dropped the table |
| `SELECT pg_sleep(1)` | Rejected (function not on the allowlist) | Ran |

The table row worth reading twice is the fourth one. In unrestricted mode, a two-statement string that ends the current transaction and drops a table went straight through, and `orders` was gone. That is the documented behavior of unrestricted mode, not a bug. It is also exactly the call an agent can make when it misreads a task. The README positions unrestricted mode for development databases that "can be recreated or restored from backups"; take that literally.

Restricted mode is stricter than "read-only". Ordinary function calls outside its allowlist fail validation even when they cannot write, so some legitimate diagnostic queries need rewriting. Rejections come back as tool errors the agent can see and retry.

Restricted mode protects integrity, not confidentiality. It still returns any row the connecting role can read. Use a role with only the grants the agent needs; the upstream README says the same. Its parser-based protection also assumes no unsafe stored-procedure languages are installed on the database.

## Which tools need extensions

All nine tools registered in both modes: `list_schemas`, `list_objects`, `get_object_details`, `execute_sql`, `explain_query`, `get_top_queries`, `analyze_workload_indexes`, `analyze_query_indexes`, and `analyze_db_health`. Three of them depend on extensions:

- **`get_top_queries` needs `pg_stat_statements`.** Without it, the tool returns installation instructions instead of data. On self-managed Postgres the library must be in `shared_preload_libraries` (a restart), and then you run `CREATE EXTENSION pg_stat_statements;` in the target database. With both in place, our restricted-mode call returned per-query timings.
- **`analyze_query_indexes`, `analyze_workload_indexes`, and hypothetical indexes in `explain_query` need `hypopg`.** Our Debian PostgreSQL 17 build did not include it, and each call returned a message saying hypopg is not available, with package names to install. `hypopg` is a separate package on most self-managed installs.
- Managed services such as RDS, Cloud SQL, and Azure usually offer both extensions; you still need a role allowed to run `CREATE EXTENSION`.

One test-environment trap: our first cluster was initialized with the default `SQL_ASCII` encoding. Psycopg then returned some text values as bytes, and the index tools failed with "Error determining PostgreSQL version". Recreating the cluster with UTF-8 encoding fixed it. If you see that error against a scratch database, check `SHOW server_encoding` before suspecting the server.

## Index advice needs real statistics

The tuning tools are the reason to choose Postgres MCP Pro, and they are only as good as the data behind them. `pg_stat_statements` reflects the workload that actually ran on that server, and hypopg estimates use that database's planner statistics. Pointing the tuning tools at a small fixture database gives confident advice about a workload you do not have. Run them in restricted mode against production or a production-sized replica.

## Where PGSandbox fits instead

Postgres MCP Pro and PGSandbox answer different questions. Postgres MCP Pro inspects and tunes a database you already run. [PGSandbox](/) gives an agent a new database it is allowed to break: each task gets a tracked database and a scoped login role, `run_sql` returns bounded results, `schema_diff` compares structure before and after a migration, and `delete_database` or `cleanup_expired` removes it afterwards.

So the safe split is:

- **Questions or tuning on a real database:** Postgres MCP Pro in restricted mode, with a narrowly granted role.
- **Writes, migrations, seed data, bug reproductions:** a disposable database, not unrestricted mode on a database someone else depends on.

PGSandbox is the wrong choice when you need answers from production data or workload-based index advice; its plans come from whatever you put into the sandbox. The [Postgres MCP server chooser](/blog/which-postgres-mcp-server/) maps the other options by job, and the [safety checklist](/blog/postgres-mcp-server-safety-checklist/) covers credentials and tool scope for any of them. To try the disposable-database side, [install PGSandbox and run a first sandbox](/docs/install/).
