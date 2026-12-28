+++
title = "Run Integration Tests in a Disposable Postgres Database"
slug = "run-integration-tests-disposable-postgres-database"
description = "Give each integration test run its own disposable Postgres database: build a template once, copy it per run or per pytest shard, export DATABASE_URL, and delete it on exit."
author = "PGSandbox Team"
date = "2026-07-22"
draft = false
+++
To run integration tests in a disposable Postgres database, create a fresh database before the test process starts, pass its connection string to the tests in `DATABASE_URL`, and delete it when the process exits, whether the tests passed or failed. Add a lifetime limit so a killed job cannot leave the database behind. For parallel suites, give each shard its own copy instead of sharing one database.

This guide shows that flow with the open-source [PGSandbox runner](https://github.com/LVTD-LLC/pgsandbox): build a template once, copy it for every run, and clean up with a shell `trap` plus a TTL. It also shows the hosted `./pg-cloud` option for jobs that should not install PostgreSQL server tools.

If your tests already start containers, compare this with [Testcontainers Postgres](/blog/testcontainers-vs-disposable-postgres-sandboxes/). If you want the database inside the test process, see [embedded Postgres vs PGlite](/blog/embedded-postgres-vs-pglite-for-tests/). PGlite allows only one connection at a time, so it cannot run lock, isolation or deadlock tests that need several real sessions.

## What a disposable test database needs

A database counts as disposable when four things are true:

- **Known starting state.** Every run starts from the same schema and fixtures, not from whatever the last run left behind.
- **Real PostgreSQL.** Constraints, locks, isolation levels and extensions behave as they do in production. PostgreSQL's [regression test documentation](https://www.postgresql.org/docs/current/regress-run.html) makes the same split: you can test against an installed server or a temporary one.
- **No shared mutable state.** Two runs, or two shards of one run, cannot see each other's writes.
- **Guaranteed cleanup.** Deletion happens on success, on failure and, through an expiry, when the job is killed.

Each PGSandbox run is a separate PostgreSQL cluster copied from a stopped template, so cluster-level settings are isolated too. For the difference between this and `CREATE DATABASE ... TEMPLATE`, see [template databases vs task sandboxes](/blog/postgres-template-database-vs-task-sandbox/).

## Build the template once

The runner is a single Python script. It runs on Linux as a non-root user and needs Python 3, GNU coreutils and PostgreSQL server tools. Set `PGBIN` to the server binary directory (the default is `/usr/lib/postgresql/17/bin`). Follow the [runner guide](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md) for the account setup.

Write your schema and synthetic fixtures as plain SQL, then build a named template:

```bash
export PGBIN=/usr/lib/postgresql/17/bin
./pgsandbox build orders-v1 migrations/*.sql seed.sql
```

The files run in order, each in its own `psql` session with `ON_ERROR_STOP`, as the non-superuser `sandbox` role. To add extensions, pass `--extension` once per extension. The runner accepts `pgcrypto`, `citext`, `hstore` and `uuid-ossp`, and creates them first, as superuser. Their server packages must be installed.

A template name cannot be rebuilt. If you change a migration, a fixture, an extension or the PostgreSQL major version, build under a new name such as `orders-v2`. More detail is in the [runner guide](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md).

Use synthetic data only. Do not copy production records or secrets into a template. [Generating realistic test data with SQL](/blog/generate-test-data-postgres) has a script you can adapt for `seed.sql`.

## Run one test command against a fresh copy

Each test run gets its own copy of the template:

```bash
set -euo pipefail
run=$(./pgsandbox create orders-v1 --ttl 1800)
id=$(jq -r .id <<<"$run")
trap './pgsandbox delete "$id"' EXIT
export DATABASE_URL=$(jq -r .url <<<"$run")   # never log it
uv run --with pytest --with 'psycopg[binary]' pytest -q tests
```

`create` prints JSON with `id`, `url` and `expires` (Unix seconds). The copy uses `cp -a --reflink=auto`: on filesystems with reflink support the copy is copy-on-write, and elsewhere it is a full copy of the cluster. Each copy then starts its own `postgres` process with a random SCRAM password for `sandbox`.

The `trap ... EXIT` line deletes the run when the script exits for any reason the shell can handle: passing tests, failing tests, or an error under `set -e`. Your test command's exit status is still the script's exit status, so CI reports the right result.

Run your migrations in the template, not in each test run. The point of the template is that every copy starts already migrated. If the migration itself is what you're changing, see the [migration testing workflow](/blog/database-migration-testing-agent-pr/).

## Set a TTL longer than the test run

`trap` does not run if the job is killed with SIGKILL, the runner loses power or the VM disappears. The TTL covers those cases.

`--ttl` takes seconds, from 1 to 10800. The default is 10800 (three hours). A detached timer stops and deletes the run when the TTL runs out. As a fallback for reboots and interrupted timers, schedule `reap` in cron with absolute paths:

```bash
* * * * * /opt/pgsandbox/pgsandbox reap
```

If you use a custom `PGSANDBOX_HOME`, give cron the same absolute directory. Templates are never reaped. Pick a TTL that covers the slowest normal run plus time to inspect a failure. The [TTL guide](/blog/postgres-sandbox-ttl-values/) and the [runner guide](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md) cover the trade-offs.

To keep a failed database for inspection, leave out the `trap` and run `./pgsandbox delete ID` when you are done. The TTL still removes it if you forget.

## Point the application at the copy

The URL looks like `postgresql://sandbox:...@/postgres?host=/path/to/run&port=5432`. There is no TCP listener. The `host` query parameter names a private Unix socket directory, which PostgreSQL documents in [connection URIs](https://www.postgresql.org/docs/current/libpq-connect.html#LIBPQ-CONNSTRING-URIS). libpq-based clients such as psycopg accept the URL as is. If your driver does not use libpq, check that it reads the `host` parameter.

Since the socket is local and owner-only, the tests must run on the same machine and under the same account as the runner. A test container on another network namespace cannot reach it.

The database is `postgres`, owned by `sandbox`. That role is not a superuser and cannot create databases:

```text
$ psql "$DATABASE_URL" -XAtc "select current_user, rolsuper, rolcreatedb from pg_roles where rolname = current_user"
sandbox|f|f
$ psql "$DATABASE_URL" -XAtc "create database x"
ERROR:  permission denied to create database
```

This matters for frameworks that create their own test database.

### Django and pytest-django

Django's test runner normally creates a separate `test_...` database, which [requires permission to create databases](https://docs.djangoproject.com/en/stable/topics/testing/overview/#the-test-database). Against a sandbox copy, pytest-django fails during setup with `permission denied to create database`. Don't solve that by giving tests a superuser. Instead, use pytest-django's [existing-database pattern](https://pytest-django.readthedocs.io/en/stable/database.html#using-an-existing-external-database-for-tests) and migrate the copy you were given.

Build the Django settings from the URL:

```python
# settings_sandbox.py (import your normal test settings first)
import os
from psycopg.conninfo import conninfo_to_dict

db = conninfo_to_dict(os.environ["DATABASE_URL"])
DATABASES = {
    "default": {
        "ENGINE": "django.db.backends.postgresql",
        "NAME": db["dbname"],
        "USER": db["user"],
        "PASSWORD": db["password"],
        "HOST": db["host"],
        "PORT": db["port"],
    }
}
```

Then override the setup fixture in that test directory's `conftest.py`:

```python
import pytest
from django.core.management import call_command


@pytest.fixture(scope="session")
def django_db_setup(django_db_blocker):
    # Use the copy in DATABASE_URL as is: no CREATE DATABASE, no test_ prefix.
    with django_db_blocker.unblock():
        call_command("migrate", interactive=False, verbosity=0)
```

Run it with `python -m pytest --ds=settings_sandbox` so the settings module is importable. Keep `@pytest.mark.django_db` on database tests so each test still rolls back. The override does not request the original fixture, because that would create a database again. Only point this at a disposable copy. Migrations and flushes change whatever database they're given.

## Run pytest shards on separate databases

To parallelize a suite, split it into shards that don't overlap and give each shard **its own copy of the same template**. All shards start from the same state, and none of them can see another shard's writes. Creating a copy does not replay migrations, so adding a shard means one more copy, not one more migration run. For the tests inside one shard, see [how to reset the database between tests](/blog/reset-postgres-database-between-tests).

This script creates one copy per shard, runs the shards in parallel and deletes every copy on exit:

```bash
#!/usr/bin/env bash
# run-shards.sh
set -euo pipefail
sb=${PGSANDBOX:-./pgsandbox}   # path to the runner script
ids=()
cleanup() {
  for id in "${ids[@]}"; do
    "$sb" delete "$id" || echo "delete failed for run $id; TTL will reclaim it" >&2
  done
}
trap cleanup EXIT

pids=()
for shard in accounts billing; do
  run=$("$sb" create orders-v1 --ttl 1800)
  ids+=("$(jq -r .id <<<"$run")")
  DATABASE_URL=$(jq -r .url <<<"$run") \
    uv run --with pytest --with 'psycopg[binary]' pytest -q "tests/$shard" &
  pids+=("$!")
done

status=0
for pid in "${pids[@]}"; do
  wait "$pid" || status=1
done
exit "$status"
```

The run fails if any shard fails, and the `cleanup` loop still deletes every copy. Replace `accounts` and `billing` with directories that exist in your suite, and check that the shards together cover all of it.

To check isolation in a new setup, write two shards that would break each other if they shared a database. In our test, both shards started from a template with two orders: `42` open and `43` paid. One shard marks order 42 paid, commits, and asserts that two orders are paid. The other deletes paid orders, commits, and asserts that only order 42 remains, still open.

```python
# tests/conftest.py
import os
import psycopg
import pytest

@pytest.fixture
def conn():
    with psycopg.connect(os.environ["DATABASE_URL"]) as connection:
        yield connection

# tests/accounts/test_orders_paid.py
def test_mark_open_order_paid(conn):
    conn.execute("UPDATE orders SET status = 'paid' WHERE id = 42")
    conn.commit()
    assert conn.execute("SELECT count(*) FROM orders WHERE status = 'paid'").fetchone() == (2,)

# tests/billing/test_orders_delete.py
def test_delete_paid_orders(conn):
    conn.execute("DELETE FROM orders WHERE status = 'paid'")
    conn.commit()
    assert conn.execute("SELECT id, status FROM orders").fetchall() == [(42, "open")]
```

On separate copies, both shards pass. Afterwards, copy 1 held `42:paid, 43:paid` and copy 2 held `42:open`. When we ran both test files against a single copy, `test_delete_paid_orders` failed. With a shared database, one of the two always fails, whichever commits first. When we broke one assertion on purpose, the script exited 1, and in every case the runs directory was empty afterwards.

Why not pytest-xdist workers against one URL? The workers would share one database and could see each other's commits. If you use xdist, give each worker its own copy. Otherwise, run separate pytest processes, as the script above does.

### Example GitHub Actions job

We have not run this workflow in GitHub Actions. It follows the runner README: PostgreSQL server tools from apt, `PGBIN` pointing at them, and a checkout of `LVTD-LLC/pgsandbox`. Ubuntu 24.04 packages PostgreSQL 16, which is one of the majors the runner's CI covers.

```yaml
name: integration
on: pull_request
permissions:
  contents: read
jobs:
  pytest-shards:
    runs-on: ubuntu-24.04
    env:
      PGBIN: /usr/lib/postgresql/16/bin
      PGSANDBOX: ${{ github.workspace }}/pgsandbox-runner/pgsandbox
    steps:
      - uses: actions/checkout@v6
      - uses: actions/checkout@v6
        with:
          repository: LVTD-LLC/pgsandbox
          path: pgsandbox-runner
      - uses: astral-sh/setup-uv@v7
      - run: sudo apt-get update && sudo apt-get install -y --no-install-recommends postgresql-16 jq
      - run: '"$PGSANDBOX" build orders-v1 migrations/*.sql seed.sql'
      - run: ./run-shards.sh
```

GitHub-hosted runners are fresh VMs, so this job builds the template every time and the VM itself is the final cleanup. Templates only pay off across jobs on a persistent, single-team runner or a dedicated account. For that setup, also install the cron `reap` fallback.

## Use a hosted database instead

If the CI job should not install PostgreSQL server tools, use the hosted API at pgsandbox.dev, which is in beta. You need [uv](https://docs.astral.sh/uv/) and a personal key from [Settings](https://pgsandbox.dev/settings), stored as the CI secret `PGSANDBOX_API_KEY`. From a checkout of the runner repository:

```bash
./pg-cloud --version 17 --extension pgcrypto -- psql -c 'select version()'
./pg-cloud --template orders-v1 --ttl 900 -- npm test
```

The wrapper creates a database and sets `DATABASE_URL` and the standard [libpq variables](https://www.postgresql.org/docs/current/libpq-envars.html) (`PGHOST`, `PGPORT` and the rest) for the child command. It forwards a private loopback port to the worker over an authenticated WebSocket on HTTPS, so no database port is public and no SSH key is needed. It requests deletion even if the tests fail. Hosted templates are uploaded as plain SQL through the API (see [hosted databases](/docs/api)). For shards, start one `./pg-cloud ... -- <shard command>` per shard. Each one gets its own database.

We could not test the hosted API for this post. The beta limits are three live databases and five stored templates per account, 1 MiB requests and 320 MiB of temporary storage per cluster. Supported extensions are pgcrypto, uuid-ossp, hstore, citext, pg_trgm and btree_gist. Running databases may be lost during maintenance. Retry HTTP 429 with backoff.

## Limits to know

- **Linux only, one trusted account.** The runner assumes trusted inputs and a single trusted Linux user. Do not run untrusted pull requests, tenants or code against it. Use disposable VMs to separate untrusted jobs.
- **Synthetic data only**, locally and hosted.
- **Runner extensions** are pgcrypto, citext, hstore and uuid-ossp.
- **Same machine.** The URL points at a local Unix socket. For a remote worker your team controls, the repository has `pg-run` over SSH socket forwarding (see the README).
- **MCP does not run your test command.** An agent connected to the hosted [MCP server](/docs/mcp) can build a template, start a database, run SQL in it and delete it. Your test suite still needs its own connection, through `./pg-cloud` for example. With the runner, create a short-lived copy and hand a trusted agent the URL.

## Troubleshooting

| Symptom | Likely cause | Next step |
| --- | --- | --- |
| `Template exists; use a new version name` | Rebuilding an existing name | Build `orders-v2`; template names are immutable |
| `permission denied to create database` | Framework creates its own test database | Use the existing-database fixture shown above |
| Driver cannot connect | Driver ignores the `host` URL parameter, or runs in another container | Use a libpq-based driver, or run tests next to the runner |
| Shards see each other's rows | Both shards received the same URL | Call `create` once per shard |
| Copies left after a killed job | `trap` did not run | Wait for the TTL, or run `./pgsandbox reap` |
| `Choose a short, simple PGSANDBOX_HOME` | State path too long for a Unix socket | Use a short absolute path |

## FAQ

### Does each test run start a new PostgreSQL server?

Yes. Each run is its own PostgreSQL cluster copied from a stopped template, with its own `postgres` process and socket. Copies start already migrated, and the template is built once per version.

### Which TTL should CI use?

Something longer than your slowest normal run. The `trap` handles normal exits; the TTL and cron `reap` handle killed jobs. The maximum is 10800 seconds.

### Should every pytest shard get a separate database?

Yes, if the shards run at the same time and write data. Use one copy per shard, all from the same template.

The examples in this post were tested on December 18, 2026 with the PGSandbox runner and PostgreSQL 17.12 on Linux, Python 3.14, pytest 9.2.0, psycopg 3.3.10, Django 6.1.4 and pytest-django 4.14.0. The GitHub Actions job and the hosted API were not tested.
