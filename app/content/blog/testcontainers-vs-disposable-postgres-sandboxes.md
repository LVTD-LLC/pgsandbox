+++
title = "Testcontainers vs Disposable Postgres Sandboxes"
slug = "testcontainers-vs-disposable-postgres-sandboxes"
description = "Testcontainers Postgres and PGSandbox both give each test run a full, throwaway PostgreSQL server. Compare setup, Docker needs, migrations, cleanup and limits."
author = "PGSandbox Team"
date = "2026-07-03"
draft = false
+++
Testcontainers and PGSandbox both give a test run its own full PostgreSQL server that disappears afterwards. Testcontainers starts that server from a Docker image inside your test code. PGSandbox copies a prebuilt cluster template on a Linux host with no Docker involved, so the schema and fixtures are already in place when the run starts.

Choose Testcontainers when your tests already run Docker or need other services next to Postgres. Choose a disposable sandbox when you only need PostgreSQL, Docker is unavailable or unwanted, or replaying migrations at the start of every run is the slow part.

| Need | Better fit |
| --- | --- |
| Postgres plus Redis, Kafka or other services in one test | Testcontainers |
| Tests already run with a Docker runtime available | Testcontainers |
| No Docker on the CI runner or developer machine | PGSandbox runner |
| Every run should start with migrations and seed data already applied | PGSandbox template |
| A trusted agent or script needs a short-lived connection string | PGSandbox runner |

## What Testcontainers gives you

Testcontainers is a library for tests that need real dependencies instead of mocks or in-memory substitutes, wrapped in Docker containers ([getting started](https://testcontainers.com/getting-started/)). The Postgres module starts a PostgreSQL container from test code and hands you its connection details.

The official [PostgreSQL module page](https://testcontainers.com/modules/postgresql/) lists one dependency and one start call per language. Two of them:

```bash
pip install testcontainers[postgres]
```

```python
with PostgresContainer("postgres:16") as postgres:
    engine = sqlalchemy.create_engine(postgres.get_connection_url())
```

```bash
npm install @testcontainers/postgresql --save-dev
```

```js
const container = await new PostgreSqlContainer("postgres:13.3-alpine").start();
```

The same page covers Java, Go, .NET and Rust. Every variant makes the same assumptions:

- A Docker-compatible runtime is reachable from the test process. Testcontainers for Java documents this requirement, with local Docker or Testcontainers Cloud as options ([supported environments](https://java.testcontainers.org/supported_docker_environment/)).
- The image tag in code decides the PostgreSQL version. The runtime pulls the image if it is not cached.
- Each container is a full PostgreSQL server that starts empty. Your test setup applies the schema.
- The container stops when the `with` block, test scope or explicit `stop()` call ends.

The lifecycle follows test code. The JUnit 5 lifecycle guide explains that a static container starts once per test class, while an instance container starts before each test method and stops afterwards ([container lifecycle](https://testcontainers.com/guides/testcontainers-container-lifecycle/)). You can also call `start()` and `stop()` yourself ([manual lifecycle control](https://java.testcontainers.org/test_framework_integration/manual_lifecycle_control/)).

For an integration suite that already has Docker, this setup is short and reliable. The test is the owner and the container is the fixture.

## What a disposable PGSandbox cluster gives you

PGSandbox gives each run a fresh PostgreSQL cluster copied from a template. In PostgreSQL terms, a cluster is the collection of databases managed by one running server instance ([creating a database cluster](https://www.postgresql.org/docs/current/creating-cluster.html)). So the unit is the same as in Testcontainers: a whole server, not a database inside someone else's server.

There are two ways to run it:

1. The open-source [runner](https://github.com/LVTD-LLC/pgsandbox), a single Python script called `./pgsandbox`. It runs on Linux as a non-root user and needs Python 3, GNU coreutils and the PostgreSQL server tools. `PGBIN` points at those tools and defaults to `/usr/lib/postgresql/17/bin`. The runner's CI covers PostgreSQL 13 to 18.
2. The hosted API at pgsandbox.dev, currently in beta, used through the `./pg-cloud` wrapper in the same repo.

The differences from Testcontainers are on the setup side:

- **No Docker.** The runner starts an ordinary `postgres` process from the server tools on the host.
- **Template first.** You build a template once from your migration and seed files. Each run copies that stopped cluster, so it starts with the schema and fixtures already applied.
- **PostgreSQL only.** There are no other services. If a test needs Redis next to Postgres, the sandbox does not start it.

## The runner flow

Build the template once per template version:

```bash
export PGBIN=/usr/lib/postgresql/17/bin
./pgsandbox build orders-v1 migrations/*.sql seed.sql --extension pgcrypto
```

Each SQL file runs in its own `psql` session with `ON_ERROR_STOP`, in order, as the non-superuser `sandbox` role. Extensions are created first, as superuser. The runner accepts `pgcrypto`, `citext`, `hstore` and `uuid-ossp` for `--extension`, provided the server packages are installed. The [runner guide](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md) covers setup.

Then create one copy per test run:

```bash
run=$(./pgsandbox create orders-v1)            # prints JSON {"id","url","expires"}
id=$(jq -r .id <<<"$run")
trap './pgsandbox delete "$id"' EXIT
export DATABASE_URL=$(jq -r .url <<<"$run")    # never log it
npm test
```

`create` copies the template cluster with `cp -a --reflink=auto`. That is copy-on-write on filesystems that support reflinks and a full copy elsewhere. The copy gets its own `postgres` process with no TCP listener, only a private Unix socket in a directory with mode 0700. The runner sets a random SCRAM password for the `sandbox` login role and prints the connection URL.

The `trap` deletes the run when the shell exits, whether the tests pass or fail. Your test code reads `DATABASE_URL` instead of a container object.

## Cleanup and TTL

In Testcontainers, cleanup is tied to the test lifecycle. When the process exits, the container is stopped.

The runner has three layers:

- `./pgsandbox delete ID` stops and removes a run. The `trap` above calls it.
- Every run has a deadline. `--ttl SECONDS` accepts 1 to 10800 and defaults to 10800, three hours. A detached timer stops and deletes the run when the deadline passes, even if your script never called `delete`.
- `./pgsandbox reap` removes expired runs. Schedule it in cron as a fallback for reboots or interrupted timers:

```
* * * * * /opt/pgsandbox/pgsandbox reap
```

Templates persist until you remove them. The [runner guide](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md) covers the details.

## Migrations: replay every run, or build once

This is the biggest practical difference.

A Testcontainers Postgres container starts as an empty server. Most suites then run their migration tool or an init script before the first test. That keeps the setup honest, but the work repeats on every run and grows with the migration history.

A PGSandbox template moves that work to build time. Every `create` starts from a cluster where the migrations and seed data have already run. The trade-off is versioning. A template name cannot be rebuilt:

```text
Template exists; use a new version name
```

When a migration, fixture, extension or PostgreSQL major version changes, build a new template such as `orders-v2`. One approach is to derive the name from a hash of the migration files, so CI builds a new template only when they change.

If you want to verify the migrations themselves, keep a job that replays them on an empty server. The [migration testing guide](/blog/database-migration-testing-agent-pr/) covers that check.

## Isolation and permissions

Both tools isolate at the server level. Two Testcontainers containers share nothing but the Docker host. Two PGSandbox runs share nothing but the template they were copied from and the host they run on.

We checked this with the runner and PostgreSQL 17.12 for this post. We created two copies of a template with two seed rows, deleted every row in the first copy, and the second copy still had two rows. Because each run is a whole cluster, cluster-wide objects such as roles and server settings belong to that run alone.

Inside a run, tests connect as `sandbox`, which is not a superuser and owns the `postgres` database:

```sql
select current_user, rolsuper from pg_roles where rolname = current_user;
--  sandbox | f

create database scratch;
-- ERROR:  permission denied to create database
```

Testcontainers images usually give you the superuser `postgres` role, or one you configure. If your tests create extra databases, change server settings or need superuser features, check whether that still works as `sandbox` before you switch. PostgreSQL's [`CREATE DATABASE` docs](https://www.postgresql.org/docs/current/sql-createdatabase.html) explain that the caller needs superuser or `CREATEDB`.

## The hosted option

If the machine running tests is not Linux, or you do not want to install PostgreSQL server tools, the hosted API runs the same model on PGSandbox workers:

```bash
./pg-cloud --version 17 --extension pgcrypto -- psql -c 'select version()'
./pg-cloud --template orders-v1 --ttl 900 -- npm test
```

The wrapper needs `uv` and a `PGSANDBOX_API_KEY` from your account settings. It provisions a database and sets `DATABASE_URL` and the libpq variables such as `PGHOST` and `PGPORT` for the child command. It bridges a private loopback port to the worker over an authenticated WebSocket on HTTPS, so there is no public database port and no SSH key. It requests deletion even when the tests fail.

The beta has firm limits: 3 live databases and 5 stored templates per account, 1 MiB requests, 320 MiB of temporary storage per cluster, and the extensions `pgcrypto`, `uuid-ossp`, `hstore`, `citext`, `pg_trgm` and `btree_gist`. Running databases may be lost during maintenance, and HTTP 429 responses should be retried with backoff. See the [API docs](/docs/api) before wiring it into CI.

## Side-by-side

| Dimension | Testcontainers Postgres | PGSandbox |
| --- | --- | --- |
| Unit of isolation | Full server in a container | Full cluster copied from a template |
| Runtime needed | Docker-compatible container runtime | Linux, Python 3, coreutils, PostgreSQL server tools; or the hosted beta |
| Version choice | Image tag in code | `PGBIN` on the runner; `--version` 13 to 18 when hosted |
| Starting state | Empty server; tests apply schema | Template with migrations and seed applied |
| Connection | Read from the container object | `DATABASE_URL` from `create` or set by `pg-cloud` |
| Login role | Usually superuser | Non-superuser `sandbox` |
| Cleanup | Test scope or `stop()` | `delete`, TTL timer, `reap` in cron |
| Other services | Any container image | PostgreSQL only |

## Limits to know before switching

- **Linux only.** The runner needs a Linux host and runs as a non-root user.
- **Trusted single account.** The runner is built for one trusted Linux account with trusted inputs. It is not a multi-tenant service for untrusted code. Use synthetic data only, never production data or secrets.
- **Extensions.** The runner accepts four extensions. The hosted beta accepts six.
- **No extra services.** Keep Testcontainers for tests that need more than Postgres.
- **Agents.** The hosted [MCP server](/docs/mcp) lets an agent build a template, start a database from it and delete it. It does not run SQL itself. On the runner, create a short-lived run and pass a trusted agent the connection string.

## Using both

They do not compete for every job. A common split is to keep Testcontainers for the suites that start several services, and move Postgres-only integration tests to template copies so they skip Docker and migration replay. Both hand the test process a connection string, so the test code changes little. Often only the fixture that produces the URL changes.

For a step-by-step version of the PGSandbox side, see [running integration tests against a disposable Postgres database](/blog/run-integration-tests-disposable-postgres-database/). If you want to avoid a server process entirely, the [embedded Postgres vs PGlite guide](/blog/embedded-postgres-vs-pglite-for-tests/) compares in-process options.

## FAQ

### Is PGSandbox a replacement for Testcontainers?

For Postgres-only tests on Linux, it can be. For tests that need other containers, no. Testcontainers manages any image, and PGSandbox manages PostgreSQL clusters only.

### Do I need Docker for PGSandbox?

No. The runner starts PostgreSQL from the server tools installed on the host. The hosted option runs on PGSandbox workers and needs only the `pg-cloud` wrapper and an API key.

### Is it faster than Testcontainers?

That depends on your disk, reflink support, template size and how long your migrations take. Measure on your own CI. The structural difference is that a template copy skips the migration replay, and the runner skips the image pull and container startup.

### Can I use Testcontainers' container reuse instead?

Testcontainers for Java can keep containers running between executions, but the feature needs manual opt-in and no stop call ([reuse docs](https://java.testcontainers.org/features/reuse/)). State then carries over between runs unless you reset it. A template copy gives each run a fresh starting state.

### Where do I start?

Follow the [runner guide](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md), build a template from your migration files, and wrap one test command with `create`, `trap` and `delete`. The hosted beta is by invitation: [join the waitlist](/waitlist).
