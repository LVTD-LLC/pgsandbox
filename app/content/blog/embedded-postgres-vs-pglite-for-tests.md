+++
title = "Embedded Postgres vs PGlite for Tests: 12 Checks on Both"
slug = "embedded-postgres-vs-pglite-for-tests"
description = "We ran 12 concurrency and session checks on PGlite, PGlite's socket server and embedded-postgres. See which tests PGlite passes wrongly, and how to use both."
author = "PGSandbox Team"
date = "2026-12-11"
draft = false
+++
Use PGlite for tests that need one connection. Use an embedded Postgres server for tests about locks, concurrent transactions, connection pools or timeouts.

The difference matters because PGlite often does not fail on those tests. It passes them. In our checks, two workers on one PGlite database each ran `SELECT ... FOR UPDATE SKIP LOCKED` in an open transaction, and both got the same job. Both were also told they held the same advisory lock. A real server gave each worker a different job and refused the second lock.

- **PGlite** is PostgreSQL compiled to WebAssembly. It runs inside your JavaScript process, with no server.
- **Embedded Postgres** means a library that starts a normal PostgreSQL server from your test code. There is one for Node, Java, Go and Rust. It needs no Docker.

| Your test is about | Use |
| --- | --- |
| Queries, constraints, triggers, row-level security | PGlite |
| Migrations that run one at a time | PGlite, if its version and extensions match yours |
| Job queues, locks, deadlocks, retries | Embedded Postgres |
| Connection pools, `statement_timeout`, cancelling a query | Embedded Postgres |
| Code in Java, Go or Rust | An embedded library for that language |
| Several commands or an agent sharing one database | A separate server, such as [PGSandbox](#when-neither-fits) |

PGSandbox is our product. For most JavaScript test suites, the first two are the better choice.

*Published December 11, 2026. Rewritten January 2, 2027 with test results.*

## 12 checks on PGlite and a real server

Each check uses two sessions, A and B, except `statement_timeout`, which uses one. We ran it three ways:

- **PGlite, shared:** both sessions call `db.query()` on one PGlite instance and send `BEGIN` themselves.
- **PGlite, socket:** each session is a `pg` client connected to [`pglite-socket`](https://pglite.dev/docs/pglite-socket), which lets ordinary drivers connect to PGlite.
- **Embedded Postgres:** each session is a `pg` client connected to a server started by `embedded-postgres`.

| Check | PGlite, shared | PGlite, socket | Embedded Postgres |
| --- | --- | --- | --- |
| B reads a row A changed but has not committed | **Sees the change** | **Waits for A** | Sees the old value |
| A rolls back after B inserts a row | **B's row is lost** | **B waits**, then its row stays | B's row stays |
| Two workers claim a job with `SKIP LOCKED` | **Both get job 1** | **B waits** | Jobs 1 and 2 |
| B asks for a locked row with `NOWAIT` | **Gets the row** | **B waits** | Error `55P03` |
| Both call `pg_try_advisory_lock(42)` | **Both get `true`** | **Both get `true`** | B gets `false` |
| Both read a balance of 100, then write it minus 10 | 90 | **80** | 90, one update lost |
| A and B update two rows in opposite order | **Both commit** | **Both commit** | Error `40P01`, deadlock |
| Write skew at `SERIALIZABLE` | **Both commit** | **Both commit** | Error `40001` |
| B reads A's temporary table and `SET` value | **Visible** | **Visible** | Not visible |
| A listens, B sends `NOTIFY` | A receives it | **B receives it, A does not** | A receives it |
| `statement_timeout` of 200 ms | **Ignored** | **Ignored** | Error `57014` |
| `lock_timeout` of 200 ms on a locked table | **No lock to wait for** | **Ignored, B waits** | Error `55P03` |

Bold marks a result that differs from the real server. "Waits" means B had no answer after at least two seconds, while A's transaction was open. Embedded Postgres gave the same results on PostgreSQL 17.12 and 19.0. PGlite reports 19.0, so the version does not explain the differences.

The cause is one fact: PGlite has [a single exclusive connection](https://pglite.dev/docs/). Everything that shares an instance shares one session, and a session never waits for its own locks.

How you write the code changes the result, not the cause. PGlite's own `db.transaction()` runs transactions one at a time. With it, the balance check gives 80, and workers that claim a job and mark it as taken get different jobs. The test passes, but no lock was tested.

### The socket server does not fix it

With `pglite-socket`, each client opens its own connection, so the setup looks like a server. Behind it is still one session. Transactions run one after another, which is why the balance check gives 80: the lost update that a real server allows never happens, so your test can't find it.

Locks held outside a transaction are worse, because nothing waits and nothing fails. If your code uses advisory locks to stop two workers running the same task, a test through the socket says both workers hold the lock.

The documentation says as much: the connections are [multiplexed over one](https://pglite.dev/docs/pglite-socket), and "not all use cases are guaranteed to work."

### What PGlite got right

Plenty. These gave the same result as the real server:

- A duplicate key raised `23505` with the constraint, table and detail filled in.
- A non-superuser role saw only its own rows under row-level security, and was refused a `DELETE` it had no grant for.
- `NOTIFY` inside a rolled-back transaction was not sent.
- A time zone conversion to New York, `numeric` values and `jsonb` came back the same.
- `CREATE INDEX CONCURRENTLY` and `VACUUM ANALYZE` ran.

If your tests are in this group, PGlite is real enough and much simpler to set up.

## Four PGlite surprises in a test suite

**1. `count(*)` has a different JavaScript type.** PGlite returns a number, or a `BigInt` when the value is too large for one. The `pg` driver returns a string for every `bigint`, so this passes on PGlite and breaks in production:

```js
const { rows } = await db.query('SELECT count(*) AS n FROM jobs');
const next = rows[0].n + 1; // PGlite: 1 + 1 = 2. pg: '1' + 1 = '11'
```

Run your real driver on top of PGlite, as in the next section, and you get the production type.

**2. `db.query()` inside `db.transaction()` hangs.** The transaction holds the only connection, and the outer query waits for it:

```js
await db.transaction(async (tx) => {
  await tx.query('INSERT INTO jobs DEFAULT VALUES');
  await db.query('SELECT 1'); // never returns; use tx.query
});
```

**3. `idle_in_transaction_session_timeout` can freeze the process.** We set it to 200 ms, left a transaction open for longer, and ran another query. It never returned. Node's timers stopped as well, so a timeout in your test runner can't save you. If your app sets this on connect, skip it for PGlite.

**4. Extensions are not there until you import them.** `CREATE EXTENSION pgcrypto` fails on a plain instance with `extension "pgcrypto" is not available`. Load it in JavaScript first:

```js
import { PGlite } from '@electric-sql/pglite';
import { pgcrypto } from '@electric-sql/pglite/contrib/pgcrypto';

const db = new PGlite({ extensions: { pgcrypto } });
await db.exec('CREATE EXTENSION pgcrypto');
```

Check the [extension list](https://pglite.dev/extensions/) before you commit to PGlite. Some, such as pgvector, are separate npm packages.

## Run the same tests on both

You don't have to choose for the whole suite. Write tests against a `pg` pool, run them on PGlite by default, and run everything on a server in CI.

```bash
npm i --save-dev pg @electric-sql/pglite embedded-postgres@17.12.0-beta.19
```

The first three numbers of the `embedded-postgres` version are the PostgreSQL version. Pick the one you run in production.

PGlite includes an adapter for `pg`, so both sides give your code the same `Pool`:

```js
// db.mjs
import { createServer } from 'node:net';
import { mkdtempSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import pg from 'pg';

const schema = readFileSync('schema.sql', 'utf8');

async function onPGlite() {
  const { PGlite } = await import('@electric-sql/pglite');
  const { createPgConfig } = await import('@electric-sql/pglite/node-postgres');
  const db = new PGlite();
  await db.exec(schema);
  const pool = new pg.Pool({ ...createPgConfig(db), connectionTimeoutMillis: 5000 });
  return { pool, stop: async () => { await pool.end(); await db.close(); } };
}

async function onServer() {
  const { default: EmbeddedPostgres } = await import('embedded-postgres');
  const port = await new Promise((resolve) => {
    const probe = createServer().listen(0, '127.0.0.1', () => {
      const { port } = probe.address();
      probe.close(() => resolve(port));
    });
  });
  const server = new EmbeddedPostgres({
    databaseDir: join(mkdtempSync(join(process.env.TEST_PG_ROOT ?? tmpdir(), 'run-')), 'data'),
    port,
    persistent: false,
    autoRehydrateSymlinks: true,
    initdbFlags: ['--encoding=UTF8', '--locale=C', '--no-sync'],
    postgresFlags: ['-c', 'fsync=off'], // with --no-sync: throwaway data only
    onLog() {},
  });
  await server.initialise();
  await server.start();
  const pool = new pg.Pool({
    host: '127.0.0.1', port, user: 'postgres', password: 'password', database: 'app_test',
  });
  const stop = async () => {
    pool.on('error', () => {}); // connections can still be closing when the server stops
    await pool.end();
    await server.stop();
  };
  try {
    await server.createDatabase('app_test');
    await pool.query(schema);
  } catch (error) {
    await stop(); // a typo in schema.sql must not leave a server running
    throw error;
  }
  return { pool, stop };
}

export const openDb = () => (process.env.TEST_DB === 'server' ? onServer() : onPGlite());
```

Put your tables in `schema.sql`. Ours has one:

```sql
CREATE TABLE jobs (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  status text NOT NULL DEFAULT 'queued'
);
```

Mark each test that needs a second connection. It shows up as skipped on PGlite, so nobody mistakes it for a pass:

```js
// jobs.test.mjs
import { after, before, test } from 'node:test';
import assert from 'node:assert/strict';
import { openDb } from './db.mjs';

let db;
before(async () => { db = await openDb(); });
after(() => db?.stop());

const claim = (client) => client.query(
  `SELECT id FROM jobs WHERE status = 'queued'
   ORDER BY id LIMIT 1 FOR UPDATE SKIP LOCKED`);

test('a new job is queued', async () => {
  const { rows } = await db.pool.query('INSERT INTO jobs DEFAULT VALUES RETURNING status');
  assert.equal(rows[0].status, 'queued');
});

const needsServer = process.env.TEST_DB === 'server' ? false : 'needs two connections';
test('two workers never claim the same job', { skip: needsServer }, async () => {
  await db.pool.query('INSERT INTO jobs DEFAULT VALUES');
  const a = await db.pool.connect();
  const b = await db.pool.connect();
  try {
    await a.query('BEGIN');
    await b.query('BEGIN');
    const first = await claim(a);
    const second = await claim(b);
    assert.notEqual(first.rows[0].id, second.rows[0].id);
  } finally {
    await a.query('ROLLBACK');
    await b.query('ROLLBACK');
    a.release();
    b.release();
  }
});
```

```bash
node --test                  # PGlite: 1 passed, 1 skipped
TEST_DB=server node --test   # embedded Postgres: 2 passed
```

If you forget the skip on this test, it fails. The adapter's pool has one connection, so the second `connect()` stops with `timeout exceeded when trying to connect`.

Don't rely on that. If each worker takes a connection and releases it, the pool runs them in turn, and the test can pass without testing anything. Two such workers both got `true` for the same advisory lock. Mark every concurrency test.

Three limits of this helper:

- **Each test file gets its own database,** and the tests in a file share it. To reset between tests, see [four ways to reset a Postgres database](/blog/reset-postgres-database-between-tests).
- **Each test file starts its own server** when `TEST_DB=server`. For a large suite, start one server in your runner's global setup and give each file a [template copy](/blog/postgres-template-database-vs-task-sandbox).
- **A killed run leaves the server behind.** Set `TEST_PG_ROOT` to an existing directory and [sweep it before the next run](/blog/testcontainers-vs-disposable-postgres-sandboxes#sweep-leftovers-before-the-next-run).

Both engines connect you as a superuser, which skips permission checks. Test grants and row-level security as [the login your app uses](/blog/how-to-create-postgres-test-database-agent-sql).

## Embedded Postgres in Java, Go and Rust

These start a real server too, so the last column of the table should apply. We did not run them; this comes from their documentation.

- **Java:** [zonkyio/embedded-postgres](https://github.com/zonkyio/embedded-postgres) has JUnit rules and can copy a prepared Flyway or Liquibase schema for each test. The default is PostgreSQL 14.25, so set your own version.
- **Go:** [fergusstrange/embedded-postgres](https://github.com/fergusstrange/embedded-postgres) gives each test a database and a free port. Version 2 needs Go 1.26, and a supervisor process stops PostgreSQL if your test process dies.
- **Rust:** [postgresql_embedded](https://github.com/theseus-rs/postgresql-embedded) downloads PostgreSQL when it runs, or bundles it into your binary.

## Other kinds of in-memory Postgres

- **[pg-mem](https://github.com/oguimbal/pg-mem)** is not PostgreSQL. It is a JavaScript imitation, and its README calls it "a best effort to replicate PG" with no time zone support. Use it to check which queries your code sends, not what PostgreSQL does with them.
- **A normal server with the safety settings off** is real PostgreSQL that skips waiting for the disk. The helper above uses `--no-sync` and `fsync=off`. PostgreSQL documents [the other settings](https://www.postgresql.org/docs/current/non-durability.html). Use them only for data you can lose.

## When neither fits

Both tools tie the database to one test process. That is wrong when a migration, a seed script and a test suite must share a database, or when a coding agent needs one for a whole task.

For that, PGSandbox creates a PostgreSQL server from a template and removes it at a time limit, even if your script dies. Tests connect as an ordinary user, not a superuser. There are two ways to run it:

- The open-source [runner](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md) works on Linux with PostgreSQL installed.
- The hosted version has an [API](/docs/api), a [GitHub Action](/docs/github-actions) and [tools for agents](/docs/mcp). It is in beta and by invitation: [join the waitlist](/waitlist). Use synthetic data only.

If you can use Docker, or want to compare more options, read [Testcontainers alternatives for Postgres](/blog/testcontainers-vs-disposable-postgres-sandboxes).

## FAQ

### Is PGlite real Postgres?

Yes, it is PostgreSQL's own code compiled to WebAssembly. What differs is how it runs: one session, no background processes, and no server to cancel a query or end a connection.

### Can PGlite handle multiple connections?

Not as separate sessions. `pglite-socket` accepts several clients but runs them through one session, so locks, settings and temporary tables are shared.

### Does embedded Postgres need Docker?

No. The libraries download or bundle PostgreSQL programs and start them directly. PostgreSQL refuses to run as root, which matters in some CI containers.

### Which one is faster?

We don't publish timings, because our test machine was busy. PGlite has less to do: it starts inside your process, while an embedded server must create a data directory and start PostgreSQL first.

### How was this tested?

On Linux with Node 24.22.1, PGlite 0.6.4, `pglite-socket` 0.3.5, `pg` 8.23.1 and `embedded-postgres` 17.12.0-beta.19 and 19.0.0-beta.20. We did not test macOS, Windows, browsers, Bun or Deno.
