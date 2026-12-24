+++
title = "How to Test Against Multiple PostgreSQL Versions with Coding Agents"
slug = "how-to-use-local-postgres-versions-with-coding-agents"
description = "Test migrations and SQL on every PostgreSQL major you support: one template per major, an in-test version assertion, a CI matrix, and a hosted option for majors you have not installed."
author = "PGSandbox Team"
date = "2026-07-10"
draft = false
+++
To test against several PostgreSQL versions, build one template per major from that major's own server binaries, assert the server major inside the test, and run the same migration and test suite once per major. Keep the version in the template name so a result can never be attributed to the wrong server.

Coding agents make this more important, not less. An agent that sees a green run on whatever `psql` happened to be on `PATH` will report success for a server your users do not run. The fix is to make the major an explicit input of every run and to fail fast when the server does not match.

*Published July 10, 2026. Updated December 20, 2026.*

The workflow:

1. Decide which majors you support and write them down in the repository.
2. Build one template per major, pointing `PGBIN` at that major's binaries.
3. Start every test with an assertion that the server is the expected major.
4. Run the real migration and the suite once per major, in a fresh copy that is deleted afterwards.
5. Record one result line per major in the PR.

## Why the PostgreSQL major matters in tests

Minor releases within a major are bug and security fixes. Major releases can change syntax, defaults, catalog contents and permissions, so a passing run on one major says little about another. Two documented examples:

- PostgreSQL 15 removed the default `CREATE` privilege on the `public` schema for ordinary roles. A migration that creates tables as a non-owner role can pass on 14 and fail on 15.
- PostgreSQL 18 added virtual generated columns and made virtual the default when `STORED` is omitted. The same `GENERATED ALWAYS AS (...)` text installs a stored column on 17 and a virtual one on 18. The [generated-column testing guide](/blog/test-postgresql-generated-columns) walks through that boundary.

Tooling has a direction too. The [pg_dump documentation](https://www.postgresql.org/docs/current/app-pgdump.html) states that pg_dump can dump from older servers but refuses to dump from a server newer than its own major, and that dumps load into newer servers but are not guaranteed to load into older ones. A restore test must use the client and target majors you actually ship.

## 1. Choose and record the supported majors

Write the list where both people and agents will find it, such as the README, `AGENTS.md` or the CI file. For example: "Supported PostgreSQL: 16, 17, 18. Minimum 16." An agent working on a migration then has a concrete target instead of guessing from the local machine.

If the list is long, test the oldest supported major, the newest and the one production runs. Add the others when a change touches a version-sensitive area: permissions, generated columns, `MERGE`, JSON functions, extensions or dump and restore.

## 2. Build one template per major

The open-source [PGSandbox runner](https://github.com/LVTD-LLC/pgsandbox) builds a stopped PostgreSQL cluster once, then gives each run its own copy. `build` uses the server binaries in `PGBIN` (default `/usr/lib/postgresql/17/bin`) and stores that path with the template, so every copy of that template starts on the same major.

On Debian and Ubuntu, packages from the PostgreSQL apt repository install each major under `/usr/lib/postgresql/<major>/bin`, side by side. Build a template from each one:

```bash
for v in 16 17 18; do
  PGBIN=/usr/lib/postgresql/$v/bin ./pgsandbox build app-v1-pg$v migrations/*.sql
done
```

`build` runs each SQL file in order as the non-superuser `sandbox` role and stops on the first error. A migration that one major rejects fails that major's build before any test runs.

Three rules keep the matrix honest:

- **Put the major in the name.** `app-v1-pg17` cannot be confused with `app-v1-pg18` in logs or PR notes.
- **Use a new name after any change.** Template names cannot be rebuilt. Running `build` with an existing name stops with `Template exists; use a new version name`. Change the name after editing a migration, a fixture, an extension or the server major.
- **Keep the binaries installed.** A template records the binary path, not a copy of the binaries. If `PGBIN` points at a major that is not installed, `build` fails because it cannot find `initdb`.

## 3. Assert the server major inside the test

The template name is a label. The server is the fact. Make the first statement of every run check it:

```sql
DO $$
BEGIN
  IF current_setting('server_version_num')::int / 10000 <> 17 THEN
    RAISE EXCEPTION 'expected PostgreSQL 17, got %', current_setting('server_version');
  END IF;
END
$$;
```

`server_version_num` is an integer such as `170012` for 17.12, so integer division by 10000 gives the major for PostgreSQL 10 and later. Run it with `psql -v ON_ERROR_STOP=1` so a mismatch fails the job. In application tests, read the same setting at startup and compare it to the major the job requested.

This catches the common failure in agent runs: the job meant to test 18, but a default path, a cached template or a stale environment variable gave it 17.

## 4. Run the same suite once per major

Create a fresh copy, export its URL, run the suite, then delete the copy:

```bash
v=17
run=$(./pgsandbox create app-v1-pg$v --ttl 900)    # prints {"id","url","expires"}
id=$(jq -r .id <<<"$run")
trap './pgsandbox delete "$id"' EXIT
export DATABASE_URL=$(jq -r .url <<<"$run")       # never log it
psql "$DATABASE_URL" -X -v ON_ERROR_STOP=1 -f tests/assert_pg17.sql
npm test
```

Each copy is an independent cluster on a private Unix socket with no TCP listener, owned by a non-superuser role with a random password. The `trap` deletes the run whether tests pass or fail. If the process dies first, the TTL (default three hours, at most 10800 seconds) deletes it at the deadline. See the [runner guide](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md) for the cron fallback.

In CI, make the major a matrix value rather than a loop inside one job, so each major reports its own pass or failure. The runner's own CI does exactly this: a matrix of 13 to 18, each using the official `postgres:<major>-bookworm` image and `PGBIN=/usr/lib/postgresql/$PG_MAJOR/bin`.

Limits to know:

- The runner is Linux only and built for one trusted account. Use synthetic data, never production rows or secrets.
- The `sandbox` role is not a superuser and cannot run `CREATE DATABASE`.
- Template extensions are limited to pgcrypto, citext, hstore and uuid-ossp, and each major needs its own extension packages installed.

## 5. Test a major you have not installed

Installing three majors on every laptop and agent machine is often the real obstacle. The hosted beta at pgsandbox.dev runs PostgreSQL 13 to 18 through the `./pg-cloud` wrapper from the runner repository. It needs [uv](https://docs.astral.sh/uv/) and an API key from Settings, not local server packages:

```bash
./pg-cloud --version 18 -- sh -c \
  'psql "$DATABASE_URL" -X -v ON_ERROR_STOP=1 -f tests/assert_pg18.sql &&
   psql "$DATABASE_URL" -X -v ON_ERROR_STOP=1 -f migrations/0001_init.sql &&
   npm test'
```

The wrapper sets `DATABASE_URL` for the child command and requests deletion when the command exits, even if it fails. Pass `--version` every time: the API docs state that a request without a version gets PostgreSQL 16. Hosted templates record a version as well, so `./pg-cloud --template app-v1-pg18 -- npm test` reuses a prepared schema. The beta allows three live databases and five stored templates per account; the [API docs](/docs/api) list the other limits and the extensions available. [Getting started](/docs/getting-started) and [templates](/docs/templates) cover setup.

## Read a failure by where it happened

| Where it failed | Likely cause |
| --- | --- |
| Template build for one major | The migration uses syntax, a function, a default or a permission that major treats differently |
| Version assertion | Wrong `PGBIN`, wrong template name, or the job did not pass a version |
| Tests on one major only | Behavior changed between majors: planner, defaults, generated-column kind, JSON functions |
| Restore step | Dump taken with a newer pg_dump than the target, or loaded into an older server |
| Every major | Ordinary bug in the change. Version is not the problem; fix the SQL |

A failure on one major is a compatibility result, not a flaky test. Do not retry it until it passes. Either fix the migration so it means the same thing everywhere, or record the major as unsupported.

## PR-ready version note

Keep it short enough to verify:

```text
PostgreSQL version proof
- supported: 16, 17, 18 (from README)
- 16: template app-v2-pg16 built, server 16.x asserted, suite passed
- 17: template app-v2-pg17 built, server 17.12 asserted, suite passed
- 18: hosted --version 18, server 18.x asserted, suite passed
- version-sensitive area: generated column declared STORED on all majors
- cleanup: all runs deleted
```

Record the full server version each run reported. Link the CI jobs. Do not paste database URLs.

## FAQ

### How do I check which PostgreSQL version a test connected to?

Run `SHOW server_version;` for the readable version or `SELECT current_setting('server_version_num');` for an integer you can compare. The `psql --version` output describes the client on your machine, not the server.

### Can one PostgreSQL template serve several majors?

No. A data directory belongs to one major, and a server of another major will not start on it. Build one template per major from that major's binaries.

### Do I need to test every minor release?

Usually not. Minor releases fix bugs and security issues within a major. Track the latest minor of each supported major and pin the minor only when you are reproducing a specific bug.

### Can I install several PostgreSQL versions on one machine?

Yes. Debian and Ubuntu packages from the PostgreSQL apt repository install each major under its own `/usr/lib/postgresql/<major>/bin`. The runner never uses `PATH` to pick a server; it uses the directory in `PGBIN`.

### Why use a disposable database for version tests?

Each major needs a known starting state, and a migration test changes it. A [database sandbox](/blog/what-is-database-sandbox) gives every run a clean copy and removes it afterwards. For whole suites, see [integration tests against a disposable Postgres database](/blog/run-integration-tests-disposable-postgres-database).

*Tested December 20, 2026 with PostgreSQL 17.12 through the PGSandbox runner: template build, server-major assertion (passes for 17, fails with the expected message for 18), a build against a missing PostgreSQL 18 binary directory, and the rebuild-name guard. PostgreSQL 16 and 18 runs are described from the runner's CI matrix and the PostgreSQL documentation; the hosted path was not run for this update.*
