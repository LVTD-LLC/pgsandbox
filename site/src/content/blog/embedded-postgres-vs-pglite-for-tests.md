---
title: "Embedded Postgres vs PGlite for Tests: When a Real Server Matters"
excerpt: "Compare PGlite, embedded-postgres libraries, and disposable Postgres sandboxes for tests and coding agents: connection model, Postgres fidelity, setup, and cleanup."
author: "PGSandbox Team"
status: "published"
publishedAt: "2026-12-11"
updatedAt: "2026-12-15T02:00:00Z"
tags: ["postgres", "testing", "pglite", "embedded-postgres", "comparison"]
category: "Engineering"
metaTitle: "Embedded Postgres vs PGlite for Tests"
metaDescription: "PGlite, embedded-postgres libraries, or a disposable Postgres sandbox? Compare connection model, fidelity, setup, and cleanup for tests and agent work."
canonicalUrl: "https://pgsandbox.dev/blog/embedded-postgres-vs-pglite-for-tests/"
heroImageUrl: ""
featured: false
sortOrder: 163
---
"Embedded Postgres" means two different things, and the difference decides which tests you can trust.

**PGlite** is Postgres compiled to WebAssembly and loaded as a JavaScript library. It runs inside your Node, Bun, Deno, or browser process, with no server to start. **Embedded-postgres libraries** for Go, Java, Node, and Rust do something else: they download or bundle real PostgreSQL binaries and start a normal server process for your tests, on a free port, with cleanup when the test ends.

Pick PGlite when you want the fastest possible SQL in a JavaScript test and your code only ever needs one connection. Pick an embedded-postgres library when your tests need a real server that many connections can hit at once, and you want the test framework to own its lifecycle. Pick a disposable Postgres sandbox when the database belongs to a task rather than a test process: a coding agent validating a migration, a CI job running several test commands, or a team that wants a scoped role and a cleanup record per task.

This guide compares the three using each project's own documentation as of December 11, 2026. It is a map of documented behavior, not a benchmark. PGSandbox is our product and covers the third case; the first two are often the better choice.

## The short answer

| Question | PGlite | Embedded-postgres library | Disposable Postgres sandbox (PGSandbox) |
| --- | --- | --- | --- |
| What runs | A WASM build of Postgres inside your JS process | A native PostgreSQL server process started by your test code | A database and login role inside a managed local Postgres cluster or a Postgres host you configure |
| Languages | JavaScript and TypeScript runtimes, including the browser | Per-library: Go, Java, Node, Rust, and others | Any language; the test command receives `DATABASE_URL` and libpq variables |
| Concurrent connections | One exclusive connection; a socket server can multiplex more over it | Normal Postgres connections | Normal Postgres connections |
| Who owns cleanup | Garbage collection or your test teardown | The library's test helper | A tracked delete, with TTL metadata for interrupted sessions |
| Docker required | No | No | No |
| Best fit | Fast unit tests, browser apps, demos | Integration tests owned by one language's test suite | Task-scoped databases for agents, multi-command CI sessions, migration proof |

## PGlite: Postgres as a library

PGlite's documentation describes it as "a complete WASM build of Postgres that's under 3MB Gzipped." You install `@electric-sql/pglite`, call `new PGlite()` for an in-memory database, or pass a directory path to persist data on disk. In the browser it can persist to IndexedDB.

That design gives PGlite real strengths for tests:

- **No process to manage.** The database lives and dies with the test worker. There is no port, no password, and nothing to leak between runs.
- **Real Postgres SQL.** It is Postgres code, not an emulator, so SQL syntax, types, and functions behave like Postgres rather than like a mock.
- **Extensions through its own API.** PGlite loads supported extensions, including pgvector, through its extensions option. Check the published [supported extensions list](https://pglite.dev/extensions/) before you assume one is available.

The constraint that matters for test design is the connection model. The [PGlite docs](https://pglite.dev/docs/) state that it "only has a single exclusive connection to the database." The `pglite-socket` package can expose PGlite as a Postgres server and accept several clients, but its README says that this works through "a multiplexer over the single conn, therefore not all cases might be covered," and that SSL connections are not supported.

In practice, that rules PGlite out for any test whose point is two sessions doing work at the same time:

- [Advisory lock tests](/blog/test-postgres-advisory-locks/) need one connection holding a lock while a second connection is denied.
- [Transaction isolation tests](/blog/test-postgres-transaction-isolation-levels/) need two independent top-level transactions.
- [Deadlock and lock-timeout tests](/blog/test-postgres-deadlocks-lock-timeouts/) need two sessions waiting on each other.
- Connection-pool behavior, `LISTEN`/`NOTIFY` across clients, and per-role permission checks all assume a normal server.

If your tests never do those things, PGlite is hard to beat for speed and simplicity in a JavaScript codebase.

## Embedded-postgres libraries: a real server, started by the test

Several libraries share the "embedded postgres" name. They all run genuine PostgreSQL binaries in a separate process; they differ in language and lifecycle helpers.

- **Go, [fergusstrange/embedded-postgres](https://github.com/fergusstrange/embedded-postgres).** The README says each test gets "its own database, an available port, and automatic cleanup." The first start downloads PostgreSQL and a supervisor and caches them. If the owning process panics or is killed, the supervisor shuts PostgreSQL down. It also ships a CLI, `embedded-postgres exec -- npm test`, that starts a server, supplies `DATABASE_URL` and the usual `PG*` variables, runs the command, then stops the database and returns the command's exit code.
- **Java, [zonkyio/embedded-postgres](https://github.com/zonkyio/embedded-postgres).** It runs native binaries without virtualization, integrates with JUnit rules, and can create an independent database for each test from a Flyway or Liquibase schema, using database templates to keep that fast. The README lists PostgreSQL 14.25 as the default version, changeable through a binaries BOM.
- **Node, [`embedded-postgres` on npm](https://www.npmjs.com/package/embedded-postgres).** Runs an embedded PostgreSQL database from Node.js.
- **Rust, [postgresql_embedded](https://github.com/theseus-rs/postgresql-embedded).** Downloads PostgreSQL at runtime or bundles the archive into your binary at compile time. Either way, PostgreSQL runs in a separate process, on ephemeral ports if you ask.

Because these are real servers, everything PGlite cannot do works: many connections, real locking, roles, and the normal wire protocol with your production driver. What you give up is portability across languages. The lifecycle lives inside one language's test framework. A Go helper does not help a Python migration script, and the Java rule does not help a shell-based CI step. The Go library's CLI narrows that gap for single commands.

## What about pg-mem and "in-memory Postgres"?

Searches for "in-memory Postgres for testing" usually lead to one of three things. Only one of them is a Postgres emulator.

- **[pg-mem](https://github.com/oguimbal/pg-mem)** is an emulator, not Postgres. It is a JavaScript reimplementation that runs in Node or the browser, with adapters for node-postgres, pg-promise, Knex, Kysely, TypeORM, MikroORM, and others. Its SQL parser is home-made, and the README calls the implementation "a best effort to replicate PG." It also lists known differences: materialized views behave like always-current views, there is no timezone support, number-like types such as `numeric(x,y)` are JavaScript numbers, indexes are basic, and native extensions are not implemented. In return you get instant restore points (`db.backup()` and `backup.restore()`), which make resetting state between unit tests nearly free.
- **PGlite** is real Postgres code compiled to WebAssembly, covered above. In-memory mode is its default, but its single exclusive connection still applies.
- **A normal Postgres server with non-durable settings** is real Postgres made faster. PostgreSQL's [non-durable settings](https://www.postgresql.org/docs/current/non-durability.html) page lists the options: put the data directory on a RAM disk, turn off `fsync`, `synchronous_commit`, and `full_page_writes`, checkpoint less often, or use unlogged tables. These trade crash safety for speed, which is usually fine for a throwaway test cluster and never fine for data you want to keep.

The test-design rule is the same as before. pg-mem is fine for checking that application code issues the queries you expect. When a test claims something about Postgres behavior, such as a constraint, a trigger, a numeric rounding rule, a timezone conversion, or a refresh of a materialized view, run it on real Postgres. Use PGlite for one connection and a real server for many.

## Disposable Postgres sandboxes: a database per task

A disposable sandbox moves the boundary from the test process to the task. PGSandbox is a Rust CLI and MCP server that creates one tracked PostgreSQL database and one scoped login role per task. By default it starts and reuses a managed local Postgres cluster under `~/.pgsandbox/`, without Docker and without binding `localhost:5432`. You can also point it at an explicit Postgres admin profile you control.

The shape is closest to the Go library's `exec` CLI, but it is built around the task rather than the test run:

```bash
pgsandbox with-database \
  --postgres-version 18 \
  --ttl-minutes 30 \
  --cleanup always \
  --timeout-seconds 900 \
  -- python -m pytest tests/integration
```

The child command receives `DATABASE_URL`, `PGSANDBOX_DATABASE_URL`, and the libpq variables. It keeps the command's exit code, and a timeout exits `124`. The full session contract is in the [integration test walkthrough](/blog/run-integration-tests-disposable-postgres-database/).

What a sandbox adds over an embedded library:

- **A scoped role, not a superuser.** User SQL runs with the sandbox role's credentials, so permission mistakes surface in the test instead of production.
- **The same database across several commands.** Migrate, seed, run tests, then inspect the schema, all against one database id.
- **A cleanup record.** Deletion is metadata-backed, and a TTL marks interrupted sessions as eligible for [expired cleanup](/blog/cleanup-expired-vs-manual-postgres-cleanup/).
- **Agent tools over MCP.** A coding agent can create, query with bounded results, diff schemas, and delete a sandbox without receiving admin credentials.

## Where the other tools win

A comparison that only praises its author is not useful. Three honest tradeoffs:

1. **PGlite is simpler and faster to start for single-connection JavaScript tests.** It needs no installed Postgres binaries. PGSandbox's managed runtime needs local PostgreSQL server binaries, and its `setup` command installs them through a supported package manager where it can.
2. **Embedded-postgres libraries fit native test frameworks better.** A JUnit rule or a Go `eptest.Start(t)` call gives each test its own database without leaving the test file. PGSandbox works at the command level, so per-test isolation inside one suite is still your test framework's job.
3. **Embedded libraries run on more platforms.** The Go and Rust libraries document Windows support. PGSandbox currently targets macOS and Linux on `x86_64` and `aarch64`.

## Which one should you use?

Use this checklist:

- **Your tests are JavaScript, single-connection, and speed matters most:** PGlite.
- **Your tests need locks, concurrent transactions, pools, or roles, and one language's test framework owns them:** an embedded-postgres library for that language.
- **A coding agent needs a writable database for one task, or CI runs several commands against one database:** a disposable sandbox such as PGSandbox.
- **You already run Testcontainers and like it:** keep it. The [Testcontainers comparison](/blog/testcontainers-vs-disposable-postgres-sandboxes/) covers when a container per suite is the better boundary.

You can combine them. Plenty of teams run PGlite for fast unit tests and a real server for the integration suite. The rule of thumb is that the test proving concurrent behavior must run against a real server.

## FAQ

### Is PGlite real Postgres?

It is Postgres compiled to WebAssembly, so SQL behaves like Postgres. The process model differs: one exclusive connection, running inside a JavaScript runtime. Tests that depend on multiple concurrent sessions need a normal server.

### Is pg-mem the same as PGlite?

No. pg-mem is a JavaScript emulator of Postgres with its own SQL parser and documented gaps, such as no timezone support. PGlite is the Postgres source compiled to WebAssembly. Both run in-process with no server, but only PGlite executes Postgres's own code.

### Does embedded-postgres need Docker?

No. The Go, Java, Node, and Rust libraries covered here run native PostgreSQL binaries directly. Some download them on first use and cache them.

### Can a coding agent use PGlite?

An agent can run tests that use PGlite like any other test. PGlite does not give the agent a tracked, writable database with a scoped role and cleanup that outlives a single test process. That is the job a task sandbox does.

### What is a database sandbox?

A database sandbox is an isolated, disposable database for one piece of work. The [database sandbox primer](/blog/what-is-database-sandbox/) explains the idea, and the [install guide](/docs/install/) gets PGSandbox running locally.
