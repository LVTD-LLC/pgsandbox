+++
title = "Testcontainers Alternatives for Postgres, Without Docker"
slug = "testcontainers-vs-disposable-postgres-sandboxes"
description = "Five ways to give tests a real Postgres without Docker, tested: what each needs, how it copies a schema, and what it leaves running when a test is killed."
author = "PGSandbox Team"
date = "2026-07-03"
draft = false
+++
Testcontainers needs a container runtime. On a machine without one, the Node and Python libraries stop before any database exists:

```text
Error: Could not find a working container runtime strategy
```

```text
DockerException: Error while fetching server API version: ('Connection aborted.', FileNotFoundError(2, 'No such file or directory'))
```

If you can install Docker, or a compatible runtime such as Podman or Colima, that is the smallest change. Testcontainers documents the [settings for each runtime](https://java.testcontainers.org/supported_docker_environment/), and notes that alternative runtimes are not actively tested in its main development workflow.

If you can't, or you only use containers to get a Postgres, these are the options:

| Your situation | Use |
| --- | --- |
| JavaScript tests that need one connection | PGlite |
| Node tests that need a real server | `embedded-postgres` on npm |
| Python tests, PostgreSQL installed on the machine | `pytest-postgresql` |
| Any language, and a Postgres server is already running | Template database and `createdb -T` |
| Several commands or an agent need one private server | PGSandbox |
| Tests also need Redis, Kafka or another service | Stay with Testcontainers |

PGSandbox is our product. The other four are free and often the better choice.

*Published July 3, 2026. Rewritten January 1, 2027.*

We ran all five on a Linux machine with no Docker, as an ordinary user, with the same schema: 40 migrations and 20,000 orders. We did not test Java or Go; they have their own section near the end.

## What a killed test run leaves behind

Testcontainers starts a helper container called Ryuk that removes containers after the test process dies. Without Docker there is no Ryuk, so check this before you switch.

We stopped each test run in three ways and looked for a running server and leftover data:

| Option | Ctrl-C (`SIGINT`) | `SIGTERM` | `SIGKILL` |
| --- | --- | --- | --- |
| PGlite, in memory | Nothing to leave | Nothing to leave | Nothing to leave |
| `embedded-postgres` (npm) | Clean | Clean | **Server and data stay** |
| `pytest-postgresql` | Clean | **Server and data stay** | **Server and data stay** |
| `createdb -T` script below | Clean | Clean | One database stays |
| PGSandbox runner with `trap` | Not tested | Clean | Stays until its time limit, then removed |

The PGlite row follows from how it works: the database is memory inside the test process. We ran the other rows.

Three details matter in practice:

- **`pytest-postgresql` cleans up in fixture teardown.** Python exits on `SIGTERM` without running it.
- **`embedded-postgres` can't clean up after `process.exit()` or an uncaught error.** Both left the server running. Call `await server.stop()` in a `finally` block or your test runner's global teardown, and avoid options that force the process to exit.
- **`embedded-postgres` gives its cleanup five seconds.** On a slow disk, PostgreSQL took longer to shut down, and the data directory stayed after Ctrl-C and `SIGTERM` even with `persistent: false`. With `fsync=off`, as in the example below, it finished in time.

This matters most on laptops and self-hosted CI runners, where the machine outlives the job. When you cancel a GitHub Actions run, the signals go to the step's shell, not to your test command, and the runner then kills what is left ([cancellation reference](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-cancellation)). Treat a cancelled job like the `SIGKILL` column.

### Sweep leftovers before the next run

Give each CI job or checkout its own directory for test clusters, then clear it at the start of the next run:

```bash
#!/usr/bin/env bash
# sweep.sh: stop servers and delete data that a killed test run left in TEST_PG_ROOT
set -euo pipefail
: "${TEST_PG_ROOT:?set it to a directory used only by this job}"
PGBIN=${PGBIN:-/usr/lib/postgresql/17/bin}
[[ -x $PGBIN/pg_ctl ]] || { echo "pg_ctl not found in $PGBIN" >&2; exit 1; }
mkdir -p -- "$TEST_PG_ROOT"
find "$TEST_PG_ROOT/" -path '*/global/pg_control' -printf '%h\n' |
while read -r global; do
  data=${global%/global}
  if "$PGBIN/pg_ctl" -D "$data" status >/dev/null 2>&1; then
    "$PGBIN/pg_ctl" -D "$data" -m immediate -w stop
  fi
  rm -rf -- "$data"
done
```

It deletes every PostgreSQL data directory under `TEST_PG_ROOT`. Never point it at a directory that holds a database you want, or one that another running job uses. It needs GNU `find` and `pg_ctl` from a PostgreSQL server package. In our tests it removed the leftovers of both `embedded-postgres` and `pytest-postgresql`. It does not touch databases made with `createdb -T`.

## PGlite: Postgres inside the Node process

[PGlite](https://pglite.dev/docs/about) is PostgreSQL compiled to WebAssembly. There is no server, port or password. Load the schema once and clone it for each test:

```js
import { PGlite } from '@electric-sql/pglite';
import { readFileSync } from 'node:fs';

const template = new PGlite();
await template.exec(readFileSync('schema.sql', 'utf8'));

const db = await template.clone(); // one per test
await db.query('DELETE FROM orders');

await db.close();
await template.close(); // after the last test
```

After the delete, the clone had no orders and the template still had 20,000.

Close every instance. Without the two `close()` calls, our Node process printed its result and then never exited.

Check two things first:

- **The PostgreSQL version.** PGlite 0.6.4 reported `19.0`. If production runs 17, your tests run on a different major version.
- **Connections.** PGlite has a single exclusive connection, so it can't test locks, pools or two transactions at once. Some of those tests pass anyway: see [12 checks on PGlite and embedded Postgres](/blog/embedded-postgres-vs-pglite-for-tests#12-checks-on-pglite-and-a-real-server).

## embedded-postgres: a real server from npm

The [`embedded-postgres`](https://www.npmjs.com/package/embedded-postgres) package ships PostgreSQL binaries and starts a normal server. Choose the version yourself: a plain `npm i embedded-postgres` gave us PostgreSQL 19. To match a production server on 17:

```bash
npm i --save-dev embedded-postgres@17.12.0-beta.19
```

Every current release is marked `beta`. The first three numbers are the PostgreSQL version.

```js
// db.mjs
import EmbeddedPostgres from 'embedded-postgres';
import { mkdtempSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

const root = process.env.TEST_PG_ROOT; // one directory per CI job
export const server = new EmbeddedPostgres({
  databaseDir: join(mkdtempSync(join(root, 'run-')), 'data'),
  port: Number(process.env.TEST_PG_PORT ?? 54329),
  persistent: false,
  autoRehydrateSymlinks: true,
  initdbFlags: ['--encoding=UTF8', '--locale=C'],
  postgresFlags: ['-c', 'fsync=off'], // throwaway data only
  onLog() {},
});

await server.initialise();
await server.start();
await server.createDatabase('app_template');
const setup = server.getPgClient('app_template');
await setup.connect();
await setup.query(readFileSync('schema.sql', 'utf8'));
await setup.end();

export async function freshDatabase(name) {
  const admin = server.getPgClient();
  await admin.connect();
  await admin.query(`CREATE DATABASE "${name}" TEMPLATE app_template`);
  await admin.end();
  return server.getPgClient(name);
}
```

Call `freshDatabase('test_1')` in each test, close every client, and call `await server.stop()` in your global teardown. Create `TEST_PG_ROOT` before the run; `sweep.sh` does that too. Two runs at the same time need different ports.

The package needs its install script to create symbolic links. If your npm blocks install scripts, `autoRehydrateSymlinks: true` creates the links at startup instead.

## pytest-postgresql: fixtures for Python

[`pytest-postgresql`](https://github.com/dbfixtures/pytest-postgresql) starts the PostgreSQL server installed on your machine, loads your schema into a template database, and gives each test a copy:

```bash
pip install pytest-postgresql "psycopg[binary]"
```

```python
from pathlib import Path
from pytest_postgresql import factories

pg_server = factories.postgresql_proc(
    executable="/usr/lib/postgresql/17/bin/pg_ctl",
    load=[Path("schema.sql")],   # loaded once, into a template database
)
db = factories.postgresql("pg_server")   # a fresh copy for every test


def test_delete_all(db):
    db.execute("DELETE FROM orders")
    db.commit()
    assert db.execute("SELECT count(*) FROM orders").fetchone()[0] == 0


def test_orders_are_back(db):
    assert db.execute("SELECT count(*) FROM orders").fetchone()[0] == 20000
```

Both tests pass in that order, even though the first one commits its delete.

You need the PostgreSQL server package, not only the client tools. Set `executable` if you have more than one version. To keep the data where `sweep.sh` can find it, run `pytest --basetemp="$TEST_PG_ROOT/pytest"`. `TEST_PG_ROOT` must exist. Pytest empties the `pytest` directory inside it when it starts, so use that for nothing else.

## createdb -T: copies on a server you already have

If a development or CI server is already running, you need no library. Load the schema into a database called `app_template` once, then wrap any test command:

```bash
#!/usr/bin/env bash
# with-copy.sh: run a command against a fresh copy of app_template
set -euo pipefail
name="test_$(date +%s)_$$_$RANDOM"
createdb -T app_template "$name"
trap 'dropdb --force --if-exists "$name" || echo "could not drop $name" >&2' EXIT
PGDATABASE=$name "$@"
```

```bash
./with-copy.sh npm test
```

The command's exit code is kept. Your tests must read `PGDATABASE`, or build their connection string from it. `dropdb --force` needs PostgreSQL 13 or later, and the login needs the `CREATEDB` permission.

The copy fails while anything is connected to the template:

```text
ERROR:  source database "app_template" is being accessed by other users
```

After a hard kill, list the copies that stayed. The number after `test_` is the start time in Unix seconds:

```bash
psql -d postgres -Atc "SELECT datname FROM pg_database WHERE datname ~ '^test_[0-9]+_'"
```

Drop the old ones with `dropdb --force NAME`.

The copies share one server, so roles and server settings are shared too. See [how template copies work](/blog/postgres-template-database-vs-task-sandbox) and [four ways to reset a database between tests, timed](/blog/reset-postgres-database-between-tests).

## PGSandbox: a private server per run

PGSandbox copies a whole stopped server, not one database. Each run gets its own roles and settings, and a time limit that removes it if your script dies.

The open-source [runner](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md) needs Linux, Python 3, GNU coreutils and the PostgreSQL server tools. Its `build` command takes your migration files in order, and `create` starts a copy. This example also uses `jq`:

```bash
export PGBIN=/usr/lib/postgresql/17/bin
./pgsandbox build orders-v1 migrations/*.sql seed.sql

run=$(./pgsandbox create orders-v1 --ttl 900)
id=$(jq -r .id <<<"$run")
trap './pgsandbox delete "$id"' EXIT
export DATABASE_URL=$(jq -r .url <<<"$run")    # never log it
npm test
```

We killed the owning shell of a run that had a 20-second limit. The run was still there just after the kill and gone when we checked a minute later. Schedule `./pgsandbox reap` in cron as well, because a reboot also stops the timer.

What you give up:

- **Linux only, and one trusted account.** It is not a boundary for untrusted code.
- **No superuser.** Tests connect as `sandbox`, which can't create databases or change server settings. `embedded-postgres`, PGlite and `pytest-postgresql` all gave us a superuser. That is convenient, but it hides missing grants.
- **No extensions that need a superuser.** `--extension` accepts `pgcrypto`, `citext`, `hstore` and `uuid-ossp`. Your SQL files can create other trusted extensions, such as `pg_trgm`, if they are installed.
- **A new template name for every schema change.** You can't rebuild an existing one.

The hosted version needs no PostgreSQL on your machine and works through an [API](/docs/api), a [GitHub Action](/docs/github-actions) or [MCP tools for agents](/docs/mcp). It is in beta and by invitation: [join the waitlist](/waitlist). Use synthetic data only.

## Java and Go

We did not run these. This is what their documentation says:

- **Java:** [zonkyio/embedded-postgres](https://github.com/zonkyio/embedded-postgres) runs native binaries without Docker. It has JUnit rules, and can prepare a Flyway or Liquibase schema once and copy it for each test. Its default is PostgreSQL 14.25, so set the version you use in production.
- **Go:** version 2 of [fergusstrange/embedded-postgres](https://github.com/fergusstrange/embedded-postgres) needs Go 1.26 or later. It starts a PostgreSQL server for one test, or one shared by the suite. A separate supervisor process stops PostgreSQL if the test process is killed, which covers the gap in the table above. Its command-line tool does the same for other languages: `embedded-postgres exec -- npm test`.

## When to stay with Testcontainers

- **You test against several services.** One library starts Postgres, Redis and Kafka the same way.
- **You need the exact image you deploy,** with its extensions and operating system libraries. Sort order, for example, depends on those libraries.
- **Docker is already on every machine,** and the suite is fast enough.
- **You want cleanup after a hard kill** without writing a script.

If slow migrations are the only problem, you can keep Testcontainers and copy a template database inside its container. Start one container per suite, load the schema once, and create a copy for each test.

## FAQ

### Can Testcontainers run without Docker?

Not without some container runtime. It needs one that is compatible with the Docker API, on your machine or through Testcontainers Cloud. Podman, Colima and Rancher Desktop work with [extra settings](https://java.testcontainers.org/supported_docker_environment/). With rootless Podman, the documentation tells you to turn Ryuk off, so you lose the cleanup after a kill.

### Which option is fastest?

We don't publish timings here, because our test machine was busy and the numbers moved too much. What decides it is how often you load the schema. All five load it once and copy it after that.

### Is SQLite or a mock good enough?

For code that only needs something to answer a query, maybe. Constraints, locks, types and SQL syntax differ, so a test that is about Postgres behavior should run on Postgres.

### How was this tested?

On Debian with PostgreSQL 17.12, PGlite 0.6.4, `embedded-postgres` 17.12.0-beta.19, `pytest-postgresql` 11.0.0, Testcontainers for Node 12.2.4 and for Python 4.16.0. macOS and Windows were not tested.
