---
title: "Run Integration Tests in a Disposable Postgres Database"
excerpt: "Run a repository test command against a fresh Postgres database, preserve useful failure evidence, and clean up the database with one bounded session."
author: "PGSandbox Team"
status: "published"
publishedAt: "2026-07-22"
updatedAt: "2026-12-14T02:00:00Z"
tags: ["Postgres", "integration testing", "test databases", "coding agents", "CI"]
category: "Engineering"
metaTitle: "Run Tests in a Disposable Postgres Database"
metaDescription: "Run integration tests against a fresh Postgres database with injected credentials, explicit cleanup, bounded output, and reproducible failure evidence."
canonicalUrl: "https://pgsandbox.dev/blog/run-integration-tests-disposable-postgres-database/"
heroImageUrl: ""
featured: false
sortOrder: 144
---
To run integration tests in a disposable Postgres database, create the database before the test process starts, inject its connection settings into that process, run the repository's real test command, preserve the command's exit status and bounded output, then delete or deliberately retain the database. A TTL records when an interrupted or retained session becomes eligible for expired cleanup; it does not schedule deletion.

PGSandbox packages that lifecycle into `pgsandbox with-database`. The command creates a fresh database and restricted login role, supplies standard connection variables to one child process, captures credential-redacted output, and applies an explicit cleanup policy. The application gets real PostgreSQL behavior without receiving the lifecycle credential that created the database.

This guide uses a **Session Proof Contract** with five fields: target, command, result, retention, and cleanup. If a CI job or coding agent cannot report those five fields, it has not produced a reproducible database-test result.

Still choosing a test database setup? If your tests already start containers, compare this workflow with [Testcontainers Postgres](/blog/testcontainers-vs-disposable-postgres-sandboxes/). If you want the test process itself to own the database, see [embedded Postgres vs PGlite](/blog/embedded-postgres-vs-pglite-for-tests/): PGlite runs with a single exclusive connection, so it is a poor fit for lock, isolation, or deadlock tests that need several real sessions.

## In this guide

- [Run the basic one-shot test session](#1-run-the-basic-one-shot-test-session)
- [Choose the exact Postgres target](#2-pin-the-postgres-target)
- [Prepare migrations and other prerequisites](#3-prepare-the-repository-before-the-session)
- [Handle Django, pytest, and environment aliases](#4-adapt-the-application-to-the-created-database)
- [Run pytest shards on separate databases](#run-pytest-shards-on-separate-databases)
- [Choose a cleanup policy](#5-choose-cleanup-from-the-debugging-need)
- [Read structured session results](#6-make-the-result-machine-readable)
- [Decide between one suite and several partitions](#7-partition-for-a-reason-not-by-reflex)
- [Troubleshoot failed sessions](#troubleshooting-disposable-postgres-test-sessions)

## Prerequisites

Install PGSandbox using the [setup guide](/docs/install/). Managed local PostgreSQL is the default; an explicitly configured external profile is optional. Setup can install missing PostgreSQL binaries through a supported package manager when available, but that installation path is not guaranteed.

For the PostgreSQL 18 examples below, check the same major before running your suite:

```bash
pgsandbox doctor --postgres-version 18
pgsandbox smoke-test --postgres-version 18
```

A successful smoke test creates, queries, and deletes its own disposable database. It checks runtime readiness, not your application's migrations, fixtures, or test assertions. For an external profile, verify the intended profile configuration and connection separately; a managed-local check is not proof of remote connectivity.

Run the examples from the repository root unless you pass `--repo-path` explicitly.

Set the sandbox TTL longer than the command timeout. Leave enough additional time for provisioning, cleanup, and any deliberate failure inspection. The primary complete-session examples below use a 30-minute TTL with a 15-minute command timeout; shorter snippets omit repeated flags for readability.

## Disposable Postgres test workflow at a glance

Use this sequence:

1. Prepare non-database dependencies and build artifacts.
2. Select the PostgreSQL profile or major version and required extensions.
3. Start `pgsandbox with-database` with a bounded timeout and cleanup policy.
4. Let PGSandbox inject the sandbox connection into the child process.
5. Run the repository's actual migration and test entrypoint.
6. Record the structured status, child exit code, elapsed time, and cleanup outcome.
7. Inspect a retained failure or confirm deletion.

PostgreSQL itself distinguishes tests against an installed server from tests using a temporary installation in its [regression-test documentation](https://www.postgresql.org/docs/current/regress-run.html). PGSandbox takes a narrower approach: it uses the managed local PostgreSQL cluster by default, or an explicitly configured private server, and gives each test session a fresh database and role on that server. It does not install a new server for every test run.

## The Session Proof Contract

A useful integration-test result answers five questions:

| Field | Question | Evidence |
| --- | --- | --- |
| Target | Which PostgreSQL environment received the test? | Profile, major version, requested extensions, safe database ID |
| Command | What did the repository actually run? | Direct executable plus argument list |
| Result | Did provisioning, process startup, or the tests fail? | Session status, child exit code, bounded stdout and stderr |
| Retention | Is a failed database still available for inspection? | Cleanup policy, retained flag, expiry time |
| Cleanup | Was the database deleted, already absent, or left after a cleanup failure? | Structured cleanup result |

The split matters because "tests failed" is not one condition. Provisioning can fail before the command starts. The executable can be missing. The child can return a failing exit code. The timeout can terminate the process. Tests can pass while cleanup fails. Each outcome needs a different recovery step.

The [PGSandbox MCP tool contract](/docs/mcp-tools/) covers the underlying database lifecycle operations. `with-database` is intentionally a CLI session wrapper because its job is to supervise a local child process and preserve process exit behavior.

Concurrency failures need that child-process boundary too. The [Postgres deadlock testing guide](/blog/test-postgres-deadlocks-lock-timeouts/) shows how one repository test process can hold two independent connections, coordinate opposite lock order, assert `40P01` and `55P03` separately, and leave cleanup to the enclosing disposable session.

Session-scoped features need the same boundary. The [PostgreSQL LISTEN/NOTIFY testing guide](/blog/test-postgresql-listen-notify-workflows/) keeps a dedicated listener connection alive while a second connection proves commit delivery, rollback silence, payload identity, and bounded waiting.

Serializable transaction retries use the same boundary with a different invariant. The [Postgres serialization failure retry guide](/blog/test-postgres-serialization-failure-retries/) coordinates two initial snapshots, asserts one SQLSTATE `40001`, replays the complete losing transaction, and verifies the final business state before cleanup.

If the repository has not yet proved which isolation level its invariant requires, run the [PostgreSQL transaction isolation proof](/blog/test-postgres-transaction-isolation-levels/) first. It contrasts statement snapshots, stable transaction snapshots, and Serializable write-skew rejection with two controlled connections.

Nested transaction recovery is another database behavior worth proving inside the child process. The [Postgres savepoint testing guide](/blog/test-postgres-savepoints-partial-rollbacks/) forces a unique violation, observes the failed transaction state, rolls back only the inner unit, preserves outer work, and verifies the committed rows from a new connection.

Referential-action migrations also need exact final-state checks. The [PostgreSQL foreign key cascade testing guide](/blog/test-postgres-foreign-key-cascades/) verifies installed rules, multi-level update and delete propagation, unrelated-row survival, SQLSTATE `23503`, rollback atomicity, and cleanup.

User-authored triggers need a separate declaration and behavior proof. The [PostgreSQL trigger testing guide](/blog/test-postgresql-triggers/) checks `pg_trigger`, exercises the intended firing matrix, asserts exact side effects and a control row, recovers from an expected SQLSTATE with a savepoint, and proves outer rollback removes every transactional effect.

Authorization migrations need the same real-database boundary. The [Postgres row-level security testing guide](/blog/test-postgres-row-level-security/) verifies that RLS is active for the actual sandbox owner role, then proves tenant read isolation, cross-tenant write rejection, transaction-scoped context reset, and cleanup.

Connection lifecycle failures use the same boundary without exhausting a shared server. The [Postgres connection pool testing guide](/blog/test-postgres-connection-pool-failures/) shows how to saturate a tiny application pool, terminate one same-role idle backend, and prove the driver serves a replacement query before PGSandbox cleans up.

## 1. Run the basic one-shot test session

Run a direct executable after `--`:

```bash
pgsandbox with-database \
  --postgres-version 18 \
  --ttl-minutes 30 \
  --cleanup always \
  --timeout-seconds 900 \
  -- python -m pytest tests/integration
```

PGSandbox creates a sandbox, then injects `DATABASE_URL`, `PGSANDBOX_DATABASE_URL`, and the libpq variables `PGHOST`, `PGPORT`, `PGUSER`, `PGPASSWORD`, and `PGDATABASE`. PostgreSQL documents how these variables map to connection parameters in its current [libpq environment-variable reference](https://www.postgresql.org/docs/current/libpq-envars.html).

The child command remains the repository's command. PGSandbox does not infer whether `pytest`, `cargo test`, `npm test`, or `make test` is correct. Keeping the executable and arguments explicit makes the run reviewable and avoids a shell string that can hide extra behavior.

On normal completion, the child exit code remains the command exit code. A timeout exits `124`. SIGINT and SIGTERM are translated to the conventional `128 + signal` status after PGSandbox terminates the child process group and applies cleanup. The public [`with-database` session documentation](https://github.com/LVTD-LLC/pgsandbox-mcp/blob/540cb5653460b345c3382d26465de54a8670666f/docs/agent-testing.md) defines these fields and outcomes. Those semantics let CI and an agent distinguish an assertion failure from an interrupted or timed-out session.

Tests that deliberately create in-doubt work need a stricter recovery boundary. The [PostgreSQL two-phase commit test guide](/blog/test-postgres-two-phase-commit/) shows how to resolve every prepared GID before database deletion; terminating the child process alone does not roll back a prepared transaction.

## 2. Pin the Postgres target

Choose the environment that matches the compatibility question. Use a configured profile when the test depends on profile-specific policy or connectivity:

```bash
pgsandbox with-database \
  --profile team-pg17 \
  --cleanup always \
  -- make test-integration
```

Use `--postgres-version` for a managed local major:

```bash
pgsandbox with-database \
  --postgres-version 16 \
  --cleanup always \
  -- cargo test --test postgres_integration
```

Request required extensions explicitly and repeat the flag:

```bash
pgsandbox with-database \
  --postgres-version 18 \
  --ttl-minutes 30 \
  --extension vector \
  --extension pg_trgm \
  --cleanup on-success \
  -- uv run python -m pytest tests/search
```

The selected profile must allow each extension and the server must expose its supporting files. The [extension-testing guide](/blog/test-postgres-extensions-locally/) explains how to prove availability, registration, behavior, compatibility, and cleanup separately. A provisioning failure here should stop the test command; silently running without a required extension would test a different application state.

The sandbox role does not receive `CREATEDB` or superuser authority. The [PGSandbox architecture](/docs/architecture/) keeps lifecycle authority on the administration side and task SQL on the sandbox-role side.

## 3. Prepare the repository before the session

PGSandbox owns the disposable Postgres lifecycle, not every service in the test environment. Prepare Redis, object storage, browser drivers, generated assets, and frontend bundles before starting the database session.

For example:

```bash
npm ci
npm run build
pgsandbox with-database \
  --postgres-version 18 \
  --cleanup always \
  -- make test
```

This boundary prevented a misleading conclusion in PGSandbox's own [2026-07-21 test-session measurements](https://github.com/LVTD-LLC/pgsandbox-mcp/blob/540cb5653460b345c3382d26465de54a8670666f/docs/session-benchmarks.md). A 1,173-test Rowset run first reproduced one failure because a frontend build artifact was missing. After the documented consumer prerequisite was built, the same monolithic suite passed. The sandbox lifecycle was working in both runs; the repository was not equally prepared.

Run migrations inside the child command or its test harness so they use the injected sandbox connection. If migration behavior is the subject of the change, capture schema and data evidence using the dedicated [database migration testing workflow](/blog/database-migration-testing-agent-pr/) rather than treating a green test summary as complete migration proof.

When a migration introduces partitioning, add the dedicated [PostgreSQL table-partitioning test](/blog/test-postgresql-table-partitioning/). A green application suite does not by itself prove exact range-bound routing, default-partition behavior, pruning, row movement, or the next attach/detach operation.

Prefer a repository-owned direct entrypoint for multi-step setup. For example, define `make verify-db` to run migrations, seed the minimum fixture, and then run the integration suite:

```makefile
.PHONY: verify-db
verify-db:
	python -m app.migrate
	python -m app.seed_test_data
	python -m pytest tests/integration
```

Then pass the direct executable and target:

```bash
pgsandbox with-database \
  --postgres-version 18 \
  --ttl-minutes 30 \
  --cleanup always \
  --timeout-seconds 900 \
  -- make verify-db
```

This keeps the workflow in version-controlled repository tooling. Do not hide a migration/test pipeline inside `sh -c` or `bash -c`; use a direct command with explicit arguments.

## 4. Adapt the application to the created database

Most clients will honor `DATABASE_URL` or the injected libpq variables directly. If an application expects another variable, add a repeatable alias:

```bash
pgsandbox with-database \
  --database-url-env DATABASE_URI \
  --database-url-env TEST_DATABASE_URL \
  --cleanup always \
  -- npm run test:integration
```

For a child running in Docker while PGSandbox runs on the host, use `--connection-mode local-container`. That mode rewrites a loopback host to `host.docker.internal`; Compose must still pass the injected variable into the service. Native Linux may also need a `host-gateway` mapping, and PostgreSQL still needs the correct listener and HBA rules. Non-loopback profiles are not rewritten. The [Docker-to-host Postgres guide](/blog/docker-connect-host-postgres/) covers those routing, listener, HBA, and secret boundaries.

Django needs one additional decision. Its normal test runner creates a separate `test_...` database and expects the configured role to have database-creation authority. PGSandbox roles intentionally lack `CREATEDB`. A repository adapter should tell Django to use the already-created sandbox and run migrations there. Keep that adapter in the consuming repository because settings modules, pytest fixtures, migration commands, and parallel-test behavior belong to the application.

When a pytest plugin must be importable from the checkout, prefer module invocation:

```bash
pgsandbox with-database \
  --postgres-version 18 \
  --cleanup always \
  -- uv run python -m pytest apps/core/tests/test_signals.py
```

### Run pytest-django without granting CREATEDB

Use a test-only settings module that reads the injected `PG*` variables, and replace pytest-django's database-creation fixture. Migrate the database PGSandbox already created; let PGSandbox delete it after the child exits. Do not fix a `permission denied to create database` error by handing the tests an admin URL or granting `CREATEDB`.

This recipe follows pytest-django 4.11.1's documented [existing-database fixture](https://pytest-django.readthedocs.io/en/stable/database.html#using-an-existing-external-database-for-tests) and Django 5.2's [test-database boundary](https://docs.djangoproject.com/en/5.2/topics/testing/overview/#the-test-database). A single local synthetic check used PGSandbox 0.5.0, PostgreSQL 15, Python 3.11, Django 5.2.7, pytest 8.4.2, pytest-django 4.11.1, and psycopg 3.2.10. Treat other versions and your application's migrations as a separate verification, not an implied pass.

In a dedicated settings module, keep your application's installed apps and other test settings, but replace the default database configuration:

```python
# settings_sandbox.py: import your application's test settings first.
import os

if not os.environ.get("PGSANDBOX_DATABASE_URL"):
    raise RuntimeError("Run only inside pgsandbox with-database")

DATABASES = {
    "default": {
        "ENGINE": "django.db.backends.postgresql",
        "NAME": os.environ["PGDATABASE"],
        "USER": os.environ["PGUSER"],
        "PASSWORD": os.environ["PGPASSWORD"],
        "HOST": os.environ["PGHOST"],
        "PORT": os.environ["PGPORT"],
    }
}
```

Place the following fixture in a **dedicated sandbox test directory's** `conftest.py`, not unconditionally in a shared or production test configuration:

```python
import os
import pytest
from django.core.management import call_command
from django.db import connections

def pytest_configure(config):
    if config.getoption("numprocesses", default=0) or hasattr(config, "workerinput"):
        raise pytest.UsageError("Use one pgsandbox session per pytest shard, not xdist")

@pytest.fixture(scope="session")
def django_db_setup(django_db_blocker):
    if not os.environ.get("PGSANDBOX_DATABASE_URL"):
        raise RuntimeError("Run only inside pgsandbox with-database")
    with django_db_blocker.unblock():
        with connections["default"].cursor() as cursor:
            cursor.execute(
                "SELECT current_database(), rolcreatedb, rolsuper "
                "FROM pg_roles WHERE rolname = current_user"
            )
            database, createdb, superuser = cursor.fetchone()
        if database != os.environ["PGDATABASE"] or createdb or superuser:
            raise RuntimeError("Expected the injected restricted sandbox role")
        call_command("migrate", database="default", interactive=False, verbosity=0)
    yield
    connections.close_all()
```

The override deliberately does **not** request the original `django_db_setup` fixture: that would invoke the database creation being avoided. `django_db_blocker.unblock()` permits setup SQL; it does not isolate tests. Keep `@pytest.mark.django_db` or the `db` fixture on database tests so pytest-django still applies test-level isolation. Migrations run once for this fresh session, before test execution. Never point this adapter at a valuable existing database: migrations and transactional tests can modify or flush it. The environment guard prevents an accidental ordinary invocation, but is not authentication or proof that a database is disposable.

With those files in the consuming repository, use the repository's environment and settings-module path. For example, after installing the project's locked dependencies:

```bash
pgsandbox with-database \
  --postgres-version 15 \
  --ttl-minutes 15 \
  --cleanup always \
  --timeout-seconds 120 \
  --result-format json \
  -- python -m pytest --ds=settings_sandbox tests/sandbox
```

Replace `settings_sandbox` and `tests/sandbox` with your actual module and directory. Keep the settings module importable through `python -m pytest`. Use a PostgreSQL major supported by your app and checked with `doctor`/`smoke-test`; 15 is the version of this recipe's check, not a universal recommendation.

The single-process check exercised an ORM insert, rollback isolation between tests, and a transactional test with migrated Django auth/contenttypes tables. The wrapper reported successful deletion. The configure hook rejects active xdist rather than letting several workers inherit the same database. The custom fixture bypasses [pytest-django’s normal worker-database creation](https://pytest-django.readthedocs.io/en/stable/usage.html#running-tests-in-parallel-with-pytest-xdist); removing the hook does not restore that behavior.

`--reuse-db` alone is not this adapter: it still follows pytest-django's normal test-database setup and may need to create a database. Likewise, `--no-migrations` does not migrate the sandbox in this custom fixture. Read the session's child status **and** `cleanup.deleted`; passing tests do not prove deletion. On cleanup failure, use the reported safe database ID and the explicit closeout steps below.

Do not print the injected connection variables. PGSandbox redacts its generated credentials from captured child output, but application logs should still treat database URLs and passwords as secrets.

### Run pytest shards on separate databases

For parallel CI, split the tests into non-overlapping paths and run each path in its own CI job, with **one `pgsandbox with-database` invocation per job**. This uses independent pytest processes, not workers spawned by xdist within one session. Keep the same dedicated settings module and fixture. For example, give one job `SHARD=accounts` and another `SHARD=billing`, replacing these names with directories that exist in your suite:

```bash
: "${SHARD:?Set SHARD to the test directory for this job}"
pgsandbox with-database \
  --postgres-version 15 \
  --ttl-minutes 15 \
  --cleanup always \
  --timeout-seconds 120 \
  --result-format json \
  -- python -m pytest --ds=settings_sandbox "tests/sandbox/$SHARD"
```

If jobs share a new PostgreSQL instance, run one disposable session to completion before starting the parallel jobs. In a fresh managed PostgreSQL 15.20 cluster, two first-time PGSandbox 0.5.0 sessions raced to initialize the lifecycle tables; one stopped at `provision-failed` before pytest started. A successful, serial `pgsandbox with-database --postgres-version 15 --cleanup always -- psql --version` provisions and deletes a sandbox before the jobs fan out. Use the same runtime profile the jobs will use. Jobs with independent runtimes do not share this initialization step.

Keep the [result and cleanup check](#6-make-the-result-machine-readable) for each job. On one shared PostgreSQL instance, compare the non-secret sandbox IDs: if both jobs report the same ID, the split has not established separate databases. Do not compare database names across independent PostgreSQL instances as if they were globally unique. Also check that the shard paths together cover the suite you intended to run.

A synthetic local check ran two overlapping processes after serial initialization of one managed PostgreSQL 15.20 instance with PGSandbox 0.5.0, Django 5.2.7, pytest 8.4.2, pytest-django 4.11.1, and psycopg 3.2.10. Each wrote a different committed marker and read only its own after both writes completed; both session results confirmed deletion. A separate `-n 2` invocation with pytest-xdist 3.8.0 stopped before running tests and its sandbox was also deleted. This checks database separation, not hosted CI, application-suite coverage, or isolation of shared caches and other external services.

## 5. Choose cleanup from the debugging need

The cleanup policy is part of the test design:

| Policy | Passing command | Failing command | Best use |
| --- | --- | --- | --- |
| `always` | Delete | Delete | CI and unattended agent loops |
| `on-success` | Delete | Retain until explicit deletion or expired cleanup | Active debugging |
| `keep` | Retain | Retain | Deliberate inspection or benchmark work |

Use `always` when nobody will inspect the database interactively. Use `on-success` when a failure is more useful with its database state preserved. Use `keep` only when the retained state is the point of the run.

A retained sandbox reports a safe database ID and expiry. TTL marks eligibility for `cleanup_expired`; it is not a background deletion timer. After expiry, call `cleanup_expired` explicitly or use a user-owned scheduler, then inspect its cleanup result. Keep the cleanup call scoped to the intended profile and resources. Normal session cleanup still follows the chosen `with-database` policy; inspect that result too. The [sandbox TTL guide](/blog/postgres-sandbox-ttl-values/) shows how to combine expected runtime, review buffer, and recovery margin instead of copying one large timeout everywhere.

After inspecting a failure, close the loop with tracked deletion:

```bash
pgsandbox describe-schema --database-id <database-id>
pgsandbox delete-database --database-id <database-id>
```

Inspect the deletion result rather than treating the request as proof that cleanup succeeded. Use the safe `databaseId` from the session result. Retrieve credentials only through the normal PGSandbox connection workflow and keep them out of logs, issues, and PR notes.

## 6. Make the result machine-readable

Add `--result-format json` when an agent or CI step needs stable fields:

```bash
pgsandbox with-database \
  --postgres-version 18 \
  --ttl-minutes 40 \
  --cleanup on-success \
  --timeout-seconds 1200 \
  --result-format json \
  -- make test-integration
```

The version 1 result reports a status such as `succeeded`, `provision-failed`, `child-spawn-failed`, `child-failed`, `timed-out`, `interrupted`, `cleanup-failed`, or `retained`. It also includes the safe sandbox identity, requested extensions, command exit and timing data, bounded redacted output, expiry, and cleanup state. PGSandbox does not place credentials in structured fields and redacts the exact generated URL and password from captured output. Child processes must still avoid logging transformed URLs or unrelated secrets.

### Require both a passing process and confirmed cleanup

Preserve the JSON artifact and the CLI exit code separately. A green test summary is not proof that a database was deleted. For an unattended session using `--cleanup always`, accept success only when the process exits zero **and** the versioned artifact reports a successful child and completed deletion.

The following consumer-side check follows PGSandbox 0.5.0's [version 1 JSON contract](https://github.com/LVTD-LLC/pgsandbox/blob/cda20e8e331337101a1a2109926f0e55d5a901b1/docs/agent-testing.md#version-1-json-contract). Save it in your test repository as `check-session.py`; it is not an additional PGSandbox command:

```python
import json
import pathlib
import sys


def verified_pass(path):
    try:
        result = json.loads(pathlib.Path(path).read_text())
        return (
            type(result["schemaVersion"]) is int
            and result["schemaVersion"] == 1
            and result["status"] == "succeeded"
            and bool(result["sandbox"]["databaseId"])
            and type(result["command"]["exitCode"]) is int
            and result["command"]["exitCode"] == 0
            and result["command"]["timedOut"] is False
            and result["cleanup"]["policy"] == "always"
            and result["cleanup"]["attempted"] is True
            and result["cleanup"]["deleted"] is True
            and result["cleanup"]["retained"] is False
            and result["cleanup"].get("errorCode") is None
        )
    except (OSError, ValueError, KeyError, TypeError):
        return False


if __name__ == "__main__":
    session_exit = int(sys.argv[2])
    # Never turn a failed process green because its artifact looks successful.
    sys.exit(session_exit if session_exit else
             (0 if verified_pass(sys.argv[1]) else 1))
```

Then run this Bash example from the repository root, with Python 3 and your real `make test-integration` target available. Check the selected PostgreSQL 15 runtime with `doctor` and `smoke-test` first, as in the prerequisites. Use a fresh private directory for **every attempt**, including each concurrent partition: a previous successful artifact must never stand in for a result that was not produced.

```bash
set -e
umask 077
result_dir=$(mktemp -d)
set +e
pgsandbox with-database \
  --postgres-version 15 \
  --ttl-minutes 40 \
  --cleanup always \
  --timeout-seconds 1200 \
  --result-format json \
  -- make test-integration > "$result_dir/session.json"
session_exit=$?
set -e

# Preserve this attempt's artifact using your CI's private artifact mechanism.
python3 check-session.py "$result_dir/session.json" "$session_exit"
```

The gate preserves nonzero process exits and fails closed for missing or malformed JSON, unknown schema versions, absent command data, or unconfirmed cleanup. Keep the artifact from this exact attempt with the job result; if artifact preservation itself fails, report that failure rather than hiding it with `|| true`. Review captured output before sharing: generated credentials are redacted, but unrelated application secrets are not guaranteed to be.

This pattern was checked locally with PGSandbox 0.5.0, PostgreSQL 15, Python 3.11, and a small `psql` child fixture on Debian 12. Success, child failure, timeout, and SIGTERM cases preserved their process outcomes and reported deletion. Mutated artifacts checked that the consumer gate rejects failed-cleanup data, an unknown schema, a missing command, and truncated or missing JSON. Those mutations are **not** a real cleanup-failure fault injection; the fixture is not your application suite or a hosted-runner certification.

Leave time outside the session timeout for provisioning, cleanup, and artifact preservation. GitHub's [job timeout](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#jobsjob_idtimeout-minutes) cancels the job; do not assume this script or an upload step survives SIGKILL, runner loss, or a job-level timeout. A missing result means cleanup is unconfirmed, not successful. Recover through the safe tracked database ID when available and the explicit cleanup path above. Validate your runner, PostgreSQL major, artifact access/retention, and application command before adopting this as a CI gate.

Use the status before reading the child output:

- `provision-failed`: fix the profile, version, extension policy, or Postgres connection. The child never ran.
- `child-spawn-failed`: fix the repository path or executable. No test process started.
- `child-failed`: read the bounded output and inspect the retained sandbox when policy allows it.
- `timed-out` or `interrupted`: determine whether partial application state is useful, then confirm cleanup.
- `cleanup-failed`: preserve the reported sandbox identity and retry tracked deletion.

This status-first branch is more reliable than scanning prose for words such as "failed" or assuming every nonzero result came from the test framework.

## 7. Partition for a reason, not by reflex

One sandbox per entire suite minimizes repeated provisioning, migrations, and process startup. Multiple fresh sandboxes isolate failures and can support parallel CI, but each partition pays setup cost again.

PGSandbox's [2026-07-21 session measurements](https://github.com/LVTD-LLC/pgsandbox-mcp/blob/540cb5653460b345c3382d26465de54a8670666f/docs/session-benchmarks.md) make that tradeoff concrete. On the same host, a prepared monolithic Rowset run passed 1,173 tests in 65.39 seconds wall time. Six sequential fresh-sandbox partitions passed the same 1,173 tests in 96.50 seconds, about 48% slower. The highest observed memory use across the partitions was about 9% lower than the monolithic run, and a failure would have been isolated to a smaller database scope.

Those numbers are workload-specific, not a general benchmark promise. They support a decision rule:

- Prefer one session when the repository is prepared, the suite fits available memory, and tests already isolate their state.
- Partition by stable boundaries when you need failure isolation, lower peak memory, parallel CI, or protection from process-level state accumulation.
- Measure both shapes on the same runner before claiming one is faster or more reliable.

Templates are also an optimization, not the correctness default. In the [same measurement record](https://github.com/LVTD-LLC/pgsandbox-mcp/blob/540cb5653460b345c3382d26465de54a8670666f/docs/session-benchmarks.md#template-yagni-gate), a synthetic 200-table, 200-index migration had a 2.457-second median fresh-create-plus-migration time and a 1.045-second median template-clone time. A template can repay its creation and invalidation cost for repeated migration-heavy sessions, but it must be keyed by every schema-affecting input. Start with fresh migrations until measurement shows a real bottleneck.

## Troubleshooting disposable Postgres test sessions

| Symptom | Likely boundary | Next action |
| --- | --- | --- |
| `provision-failed` | Target profile, version, extension, or admin connectivity | Run `pgsandbox doctor`; inspect the stable provisioning code |
| `child-spawn-failed` | Command or working directory | Check `--repo-path`, executable installation, and the direct argv |
| Application connects to the wrong database | Environment mapping | Confirm which variable the application reads; add `--database-url-env` if needed |
| Django tries to create `test_...` | Framework adapter | Configure the suite to use the injected database instead of requiring `CREATEDB` |
| Tests fail after a missing Redis or asset warning | Consumer prerequisite | Prepare the non-Postgres dependency, then rerun |
| Exit `124` | Session timeout | Narrow or partition the suite, or set a measured larger timeout |
| Passing tests but `cleanup-failed` | Lifecycle cleanup | Retry `delete-database` with the safe database ID or explicitly run scoped `cleanup_expired` after expiry and inspect the result |
| Failed database disappeared before inspection | Cleanup policy | Use `on-success` with a sufficient TTL for the next debugging run |

## PR-ready session proof packet

Record this compact result with a database-dependent change:

```text
Disposable Postgres integration test
- Target: profile=<profile>, PostgreSQL=<major>, extensions=<list>
- Command: <executable and args>
- Status: <session status>, child exit=<code>, elapsed=<duration>
- Tests: <passed/failed/skipped summary>
- Retention: policy=<always/on-success/keep>, retained=<yes/no>, expires=<time if retained>
- Cleanup: attempted=<yes/no>, deleted=<yes/no>, error=<stable code or none>
- Notes: <prepared dependencies, partition, or retained database inspection>
```

This is enough for a reviewer to tell what ran, where it ran, why it failed, and whether state remains. It does not expose the database URL.

## Frequently asked questions

### What is a disposable Postgres database for integration tests?

It is a short-lived database created for one test session, with its own role, known target version, expiry, and cleanup path. It uses real PostgreSQL behavior while preventing the test process from sharing mutable database state with unrelated work.

### Does PGSandbox start a new Postgres server for every test?

No. PGSandbox uses an existing local or private PostgreSQL server and creates a disposable database and role on it. Choose the profile or managed local major explicitly when compatibility matters.

### Which cleanup policy should CI use?

Use `always` for CI and unattended agent runs. Use `on-success` during debugging when a failed database should remain available until explicit deletion or an expired-cleanup call.

### Can Django use the injected sandbox database?

Yes, but the repository should adapt Django's test settings so the runner uses the existing injected database instead of trying to create a separate `test_...` database. The sandbox role intentionally lacks `CREATEDB`.

### Should every test partition get a separate database?

Only when the isolation or parallelism benefit repays repeated setup. Measure a monolithic session and stable partitions on the same runner. One database per suite is often faster; partitions make failures smaller and can reduce peak memory.

<script type="application/ld+json">
{
  "@context": "https://schema.org",
  "@graph": [
    {
      "@type": "HowTo",
      "name": "Run integration tests in a disposable Postgres database",
      "step": [
        {"@type": "HowToStep", "position": 1, "name": "Prepare the repository", "text": "Build required assets and start non-Postgres dependencies before the database session."},
        {"@type": "HowToStep", "position": 2, "name": "Select PostgreSQL", "text": "Choose the target profile or managed local PostgreSQL major and request required extensions."},
        {"@type": "HowToStep", "position": 3, "name": "Start the session", "text": "Run pgsandbox with-database with a timeout, cleanup policy, and direct repository command."},
        {"@type": "HowToStep", "position": 4, "name": "Use the injected connection", "text": "Configure the application to read DATABASE_URL, libpq variables, or an explicit database URL alias."},
        {"@type": "HowToStep", "position": 5, "name": "Record the result", "text": "Capture the structured session status, child exit code, elapsed time, and bounded redacted output."},
        {"@type": "HowToStep", "position": 6, "name": "Confirm cleanup", "text": "Verify deletion or record the safe identity and expiry of a deliberately retained failed database."}
      ]
    },
    {
      "@type": "FAQPage",
      "mainEntity": [
        {"@type": "Question", "name": "What is a disposable Postgres database for integration tests?", "acceptedAnswer": {"@type": "Answer", "text": "It is a short-lived database created for one test session, with its own role, known PostgreSQL target, expiry, and cleanup path."}},
        {"@type": "Question", "name": "Does PGSandbox start a new Postgres server for every test?", "acceptedAnswer": {"@type": "Answer", "text": "No. PGSandbox uses an existing local or private PostgreSQL server and creates a disposable database and role on it."}},
        {"@type": "Question", "name": "Which cleanup policy should CI use?", "acceptedAnswer": {"@type": "Answer", "text": "Use always for CI and unattended agent runs. Use on-success during debugging when a failed database should be retained until explicit deletion or an expired-cleanup call."}},
        {"@type": "Question", "name": "Can Django use the injected sandbox database?", "acceptedAnswer": {"@type": "Answer", "text": "Yes. Configure the repository's test settings to use the existing injected database instead of asking the restricted sandbox role to create another test database."}},
        {"@type": "Question", "name": "Should every test partition get a separate database?", "acceptedAnswer": {"@type": "Answer", "text": "Only when failure isolation, memory reduction, or parallelism repays repeated provisioning, migrations, and process startup. Measure both shapes on the same runner."}}
      ]
    }
  ]
}
</script>
