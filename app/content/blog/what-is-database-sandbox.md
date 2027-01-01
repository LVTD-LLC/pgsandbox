+++
title = "Ephemeral Databases and Database Sandboxes in Postgres"
slug = "what-is-database-sandbox"
description = "What an ephemeral database is, five sandbox patterns for Postgres, two short scripts that create and delete one, and what a dropped database leaves behind."
author = "PGSandbox Team"
date = "2026-07-01"
draft = false
+++
A database sandbox is an isolated database where you can run tests, migrations, seed scripts, bug reproductions, or generated SQL without changing production or anyone else's development state. When the work is done, the sandbox is thrown away or reset. It only earns the name if a mistake made inside it stays inside it.

An ephemeral database is the same idea named for its lifetime: a database created for one job, such as a test run or a pull request, and deleted when the job ends. Two scripts further down create one on your own machine.

The word covers several different setups. A rolled-back transaction, a throwaway container, a provider branch, and a copied template can all be called a sandbox. They draw the isolation boundary in different places, and that boundary decides which tests they can prove.

## The short definition

A database sandbox has four properties:

1. **Isolation.** Changes inside it are not visible to other developers, other test runs, or production.
2. **Known starting state.** It starts empty, from a fixture, or from a template, and every run starts from the same place.
3. **Limited authority.** The credential used inside it cannot reach databases it was not given.
4. **A cleanup rule.** Something removes or resets it, even when the test fails.

Most arguments about "do we have a sandbox" come down to one of these four being missing. A shared dev database has a known schema but no isolation. A forgotten container has isolation but no cleanup rule. A cloned production database has isolation but carries data that should never have left production.

## Five common patterns

| Pattern | Isolation boundary | Good fit | Main tradeoff |
| --- | --- | --- | --- |
| Shared dev database | None, or a naming convention | Early prototyping by one person | Tests and people overwrite each other's state |
| Transaction rolled back | One connection's transaction | Fast unit-style database tests | Breaks when the code commits, opens other connections, or tests transaction behaviour |
| Testcontainers or Docker | One container per suite or service | Integration tests with real dependencies | Needs a container runtime; fresh containers start from an empty database |
| Database branching | A provider-managed branch | Preview apps, QA, per-PR environments | Tied to a hosted platform and its lifecycle |
| Template copies | A copy of a prepared database or cluster | Per-run test databases with schema and fixtures already loaded | You need a build step and cleanup for the copies |

### Shared dev database

This is where most teams start: one Postgres instance on a laptop or a shared server, with a `DATABASE_URL` everyone points at. It is not really a sandbox. A migration from one branch changes the schema for every other branch. A test that deletes rows changes what the next test sees. It works until two things touch it at once.

### Transactions rolled back

Many test frameworks wrap each test in a transaction and roll it back at the end. Ecto's SQL Sandbox is a well-documented example: explicit checkout wraps a connection in a transaction and controls which processes can use it, so concurrent tests do not see each other's writes (https://hexdocs.pm/ecto_sql/Ecto.Adapters.SQL.Sandbox.html).

This is fast and needs no extra infrastructure. The limit is the boundary itself. Code that calls `COMMIT`, uses a second connection, runs a subprocess like `psql`, or depends on transaction isolation and locking behaviour cannot be tested honestly inside one rolled-back transaction. Our posts on [savepoints and partial rollbacks](/blog/test-postgres-savepoints-partial-rollbacks) and [transaction isolation levels](/blog/test-postgres-transaction-isolation-levels) show the kinds of tests that need real commits. For tests that do commit, we [timed four ways to reset the database](/blog/reset-postgres-database-between-tests).

### Testcontainers and Docker

Testcontainers starts real dependencies in throwaway containers from test code. Its docs describe on-demand isolated infrastructure where each pipeline runs with its own set of services, avoiding test data pollution (https://testcontainers.com/getting-started/).

The boundary is a whole Postgres server, so commits, multiple connections, and server settings all behave normally. The costs are a container runtime on every machine and CI runner, and the work of loading schema and fixtures into each fresh container. The guide to [running Postgres tests without Docker](/blog/testcontainers-vs-disposable-postgres-sandboxes) compares five options and says when to stay with containers.

If Docker is not available, in-process options exist too. PGlite runs a WASM build of Postgres inside a JavaScript process, and embedded-postgres libraries start a real server from test code. The [embedded Postgres vs PGlite comparison](/blog/embedded-postgres-vs-pglite-for-tests) covers what each can prove.

### Database branching

Some hosted Postgres platforms can create a branch of a database, usually tied to a pull request, preview app, or developer workspace. Some branches start with all of the parent's data and others start empty. They follow the platform's backup and billing model. Our [database branching guide](/blog/database-branching-vs-postgres-sandboxes) compares five providers and shows which migration conflicts Git misses.

### Template copies

The last pattern is to prepare a database once, with migrations and fixtures applied, then make a fresh copy for each test run.

PostgreSQL supports this inside one server. `CREATE DATABASE ... TEMPLATE` copies an existing database, and the docs note that the source database cannot have other sessions connected while it is being copied (https://www.postgresql.org/docs/current/manage-ag-templatedbs.html). Creating a database requires superuser or the `CREATEDB` privilege (https://www.postgresql.org/docs/current/sql-createdatabase.html), so whatever makes the copies needs more authority than the tests themselves.

You can also copy at the cluster level: prepare a whole stopped Postgres data directory and copy that per run. Each run then gets its own server process, its own roles, and its own settings, not just its own database. The [template database vs task sandbox post](/blog/postgres-template-database-vs-task-sandbox) compares the in-server and per-cluster versions.

## Make an ephemeral Postgres database

You can do this with the tools PostgreSQL already ships. The choice is between a temporary database on a server you already run and a temporary server. We ran both scripts below on PostgreSQL 17.12 on Linux.

### A temporary database on an existing server

Save this as `ephemeral-db.sh`. It creates a database, runs your command with `DATABASE_URL` set, and drops the database when the command ends, whether it passed or failed.

```bash
#!/usr/bin/env bash
# usage: ./ephemeral-db.sh <command that reads DATABASE_URL>
# PGHOST, PGPORT and PGUSER name a development server, never production.
set -euo pipefail
db="tmp_$(date +%s)_$$"
createdb "$db"
trap 'dropdb --force "$db"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
export DATABASE_URL="postgresql:///$db"
"$@"
```

Run it with `./ephemeral-db.sh npm test`. The login needs the `CREATEDB` privilege. In our test, creating and dropping an empty database took about 0.1 seconds, and a command that exited with status 3 still returned 3 after the drop.

### A temporary server

Save this as `ephemeral-server.sh`. It creates a whole PostgreSQL server in a temporary directory, reachable only through a Unix socket in that directory, and deletes the directory at the end.

```bash
#!/usr/bin/env bash
# usage: ./ephemeral-server.sh <command that reads DATABASE_URL>
set -euo pipefail
PGBIN=${PGBIN:-$(pg_config --bindir)}
dir=$(mktemp -d)
cleanup() {
  "$PGBIN/pg_ctl" -D "$dir/data" -m immediate -w stop >/dev/null 2>&1 || true
  rm -rf "$dir"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

"$PGBIN/initdb" -D "$dir/data" -U postgres -A trust --no-sync >/dev/null
"$PGBIN/pg_ctl" -D "$dir/data" -l "$dir/log" -w start \
  -o "-k $dir -c listen_addresses='' -c fsync=off" >/dev/null
export DATABASE_URL="postgresql:///postgres?host=$dir&user=postgres"
"$@"
```

If `pg_config` is not installed, set `PGBIN` to the directory that holds `initdb`. PostgreSQL refuses to run as root, so use an ordinary user. Creating, starting and removing a server took about 1.1 seconds on our busy test machine. `fsync=off` skips waiting for the disk, which is safe only because nobody needs this data after a crash.

Some database drivers do not accept a socket directory in the `host` part of a URL. If yours does not, check its documentation for the right form.

### What a dropped database leaves behind

`DROP DATABASE` removes one database. Some things a test creates belong to the whole server, and some block the drop, even with `--force`:

| The test left | Result of `dropdb --force` | What to do |
| --- | --- | --- |
| An open connection | Dropped, and the connection is closed, if your login may end that session. Without `--force` it fails. | Keep `--force`, and use the same login for the test |
| A role made with `CREATE ROLE` | Dropped, but the role and its settings stay | Drop the role too, or use a temporary server |
| A prepared transaction | Refused | `ROLLBACK PREPARED` in that database first |
| A replication slot in use | Refused | Stop the client that reads it |
| An idle logical replication slot | Dropped, and the slot goes with it | Nothing |
| A subscription | Refused | Drop the subscription first |

The role is the one most likely to surprise you. A test that runs `CREATE ROLE app_test` passes the first time and fails the second with `role "app_test" already exists`, although each run had a new database. With the temporary server, the same test passed twice, because its roles are deleted with it.

### When the cleanup never runs

Both scripts clean up from a shell `trap`. That covers a failed command. It does not cover `kill -9` or a machine that loses power: when we killed each script that way, the database was still there and the temporary server was still running. A `TERM` signal sent only to the script waits until the command inside finishes, and then cleanup runs.

So an ephemeral database needs a second cleanup that does not depend on the first. The database script puts the creation time in the name, which lets a scheduled job drop anything older than a day. Save this as `sweep.sql` and run it with `psql -X -d postgres -f sweep.sql`:

```sql
SELECT format('DROP DATABASE %I WITH (FORCE)', datname)
FROM pg_database
WHERE datname ~ '^tmp_[0-9]+_[0-9]+$'
  AND to_timestamp(split_part(datname, '_', 2)::bigint) < now() - interval '1 day'
\gexec
```

For a leftover temporary server, run `ps -ef | grep '[p]ostgres -D'` to find its data directory. Then run `pg_ctl -D <that directory> -m immediate stop` and delete the temporary directory that holds it.

The query drops every database whose name looks like `tmp_1798596343_12` and is over a day old, so check that nothing else on that server uses such names. In our test the query dropped the old one and kept a new one and a database called `tmp_keep`.

## What decides the right pattern

Pick by what the test has to prove, not by what is already installed.

- **Pure query logic, no commits.** A rolled-back transaction is usually enough.
- **Migrations, commits, multiple connections, locks, `LISTEN/NOTIFY`.** You need a real database per run: a container, a template copy, or a branch.
- **Server-level behaviour** such as roles, extensions, or configuration. You need a separate server per run, not just a separate database.
- **A long-lived environment people share**, like a preview app. That is a branch or staging database, not a sandbox.

Data matters as much as the boundary. Schema plus a small synthetic fixture proves most things. Copying production data into a sandbox moves the risk rather than removing it. If a task seems to need real rows, start with masked or reduced data, and treat any real-data copy as a production access decision. The [Postgres clone database sandbox guide](/blog/how-to-clone-postgres-database-sandbox) covers a one-way clone path using `pg_dump` and `pg_restore` when you do need one.

## Coding agents raise the bar

Coding agents run loops: edit code, run the tests, read the error, try again. Database work benefits from that loop, because migrations and generated SQL are much easier to judge against a real Postgres than from reading files.

An agent also makes mistakes faster than a person and is less likely to notice them. So the sandbox boundary needs to hold without relying on the agent's judgment. In practice that means:

- The agent gets a connection to one disposable database, not a shared one and never production.
- The credential is not a superuser and cannot create or drop other databases.
- The database has an expiry, so a stalled run does not leave it behind.
- Only synthetic data goes in.

A prompt that tells an agent to be careful is useful. It is not a permission boundary. To give an agent the same limits your application has, see [how to create a Postgres test database that matches production](/blog/how-to-create-postgres-test-database-agent-sql), and for reviewing database tooling you give agents, the [Postgres MCP server safety checklist](/blog/postgres-mcp-server-safety-checklist).

## How PGSandbox fits

PGSandbox uses the cluster-level template-copy pattern. You build a template once, then every test run gets a fresh PostgreSQL cluster copied from it. There are two ways to run it.

### The open-source runner

The [runner](https://github.com/LVTD-LLC/pgsandbox) is a single Python script, `./pgsandbox`, that runs on Linux as a non-root user. It needs Python 3, GNU coreutils, and the PostgreSQL server tools. The flow looks like this:

```bash
export PGBIN=/usr/lib/postgresql/17/bin

# Once per template version
./pgsandbox build orders-v1 migrations/*.sql seed.sql --extension pgcrypto

# Once per test run
run=$(./pgsandbox create orders-v1)            # prints JSON: id, url, expires
id=$(jq -r .id <<<"$run")
trap './pgsandbox delete "$id"' EXIT
export DATABASE_URL=$(jq -r .url <<<"$run")    # don't log it
npm test
```

What each step does:

- **build** creates a template cluster, creates the requested extensions as superuser, then runs each SQL file in order in its own `psql` session with `ON_ERROR_STOP`, as the `sandbox` role. Extensions on the runner are limited to `pgcrypto`, `citext`, `hstore`, and `uuid-ossp`. A template name cannot be rebuilt, so a changed migration, fixture, extension list, or major version gets a new name such as `orders-v2`.
- **create** copies the stopped template cluster with `cp -a --reflink=auto`, which is copy-on-write on filesystems that support reflinks and a full copy otherwise. It starts a dedicated `postgres` process with no TCP listener, only a private Unix socket, and sets a random password for the `sandbox` login role. That role owns the `postgres` database but is not a superuser.
- **delete** stops and removes the run. The `trap` makes that happen even when tests fail.
- **TTL.** Every run expires. `--ttl` accepts 1 to 10800 seconds and defaults to three hours. A detached timer deletes the run at its deadline, and a cron entry for `./pgsandbox reap` catches runs left behind by reboots. The [runner guide](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md) covers the setup.

Because each run is a whole cluster, two runs share nothing but the template they started from. In our test, deleting every row in one copy left the other copy with its two fixture rows. Inside a run, `current_user` is `sandbox`, the role is not a superuser, and `CREATE DATABASE` fails with `permission denied to create database`.

The [runner guide](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md) covers installation, naming and running sandboxes on a separate machine for a team.

### The hosted API

There is also a hosted API at pgsandbox.dev, currently in beta and [by invitation](/waitlist). The `./pg-cloud` wrapper in the same repo needs `uv` and an API key from your account settings:

```bash
./pg-cloud --template orders-v1 --ttl 900 -- npm test
```

The wrapper provisions a database, sets `DATABASE_URL` and the libpq variables for the child command, connects to it through an authenticated WebSocket over HTTPS rather than a public database port, and requests deletion even if the tests fail. It supports PostgreSQL 13 to 18. Beta limits are 3 live databases and 5 stored templates per account, and running databases may be lost during maintenance. The [API docs](/docs/api) have the details.

### Agents and MCP

For an agent, the sandbox is the same thing it is for a test suite: a short-lived `DATABASE_URL` from the runner, created for one task and deleted afterwards. Give it to an agent you already trust to run code in that environment, set a TTL that matches the task, and keep the data synthetic.

An agent can also start its own. The hosted [MCP server](/docs/mcp) has tools to build a template, start a database from it, run SQL, describe the schema and delete the database. The agent does not need a connection string for that. To run a test suite or another PostgreSQL client, use the `./pg-cloud` wrapper.

### Limits

- The runner is Linux only.
- It is built for one trusted Linux account running trusted code. It is not a multi-tenant boundary for untrusted users.
- Runner extensions are limited to the four listed above. The hosted beta adds `pg_trgm` and `btree_gist`.
- Use synthetic data. Neither the runner nor the hosted API is a place for production data or secrets.

## FAQ

### Is an ephemeral database the same as a temporary table?

No. A temporary table lives inside a normal database and disappears when its session ends. An ephemeral database is a complete database that several sessions can use until something deletes it.

### Is a database sandbox the same as a test database?

Not always. Many test databases are shared and long-lived, which means tests can leak state into each other. A sandbox has an isolation boundary and a cleanup rule. A fresh test database per run is a sandbox; one shared test database usually is not.

### Is a database sandbox the same as database branching?

No. Branching is one way to build a sandbox, usually on a hosted platform and usually for longer-lived environments. Transactions, containers, and template copies are others.

### Does a sandbox need production data?

No. Schema plus a small synthetic fixture covers most tests. A sandbox limits where data can change. It does not make sensitive data safe to copy.

### Is a rolled-back transaction a real sandbox?

For tests that never commit and use one connection, yes. For migrations, multi-connection code, locking, or anything that checks transaction behaviour, you need a separate database per run.

## Bottom line

A database sandbox is a disposable place for database work to be wrong. The pattern you choose decides what that work can prove. Transactions are fast but narrow. Containers and template copies give each run a real server. Branches suit environments people share for days.

For per-run test databases with schema and fixtures already loaded, a template copy per run is a simple default. That is the model PGSandbox uses.
