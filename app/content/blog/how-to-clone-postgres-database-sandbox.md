+++
title = "How to Clone a Postgres Database for Tests and Coding Agents"
slug = "how-to-clone-postgres-database-sandbox"
description = "Copy a Postgres database's schema and approved rows into a reusable template, then give every test run or coding agent its own disposable copy. Tested commands, the extension-ownership error and how to avoid it."
author = "PGSandbox Team"
date = "2026-06-30"
draft = false
+++
To clone a Postgres database for tests or a coding agent, dump the schema with `pg_dump --schema-only --no-owner --no-privileges`, dump only approved rows separately, build a template from those two plain SQL files, and give every run its own copy that is deleted afterwards. The source is read once, by you. Agents never connect to it.

Copying the database is the easy part. The parts that break are ownership, extensions and the habit of re-cloning from a shared database for every task. A template turns one careful copy into as many clean starting points as you need.

*Published June 30, 2026. Updated December 21, 2026.*

The workflow:

1. Pick a source you are allowed to copy.
2. Dump the schema without owners or grants.
3. Dump synthetic or approved rows, if the task needs rows.
4. Build a template from the two files.
5. Create a copy per run, test, delete.

## When a copy beats a blank database

Copy an existing database when a blank one would hide the bug:

- A migration must run against the real table layout, indexes and constraints.
- A query plan depends on existing indexes or extensions.
- A bug needs a particular arrangement of rows to reproduce.
- An agent has to try a destructive change somewhere it cannot hurt.

If the application owns its migrations, building the template from those migration files is usually better than dumping a database, because it tests the migrations too. Dump when the database is the source of truth, or when the migrations no longer replay cleanly.

## 1. Choose a source you are allowed to copy

In order of preference:

1. A development or staging database with realistic schema and synthetic rows.
2. A reduced or masked copy maintained for this purpose.
3. A schema-only dump of production, after a review.

Do not copy production rows into a test template. A dump is a copy of data. It will end up on CI disks, in agent workspaces and in logs. Masking and row reduction belong in the source workflow, before the dump, not after.

A schema-only dump is not automatically safe either. Comments, view and function bodies, column defaults and object names can contain private information. Read the file before you build from it.

PostgreSQL's [pg_restore documentation](https://www.postgresql.org/docs/current/app-pgrestore.html) warns that restoring a dump can execute code chosen by the source's owner. Only build from databases you trust.

## 2. Dump the schema without owners or grants

```bash
pg_dump "$SOURCE_URL" --schema-only --no-owner --no-privileges -f schema.sql
```

Keep `SOURCE_URL` in your shell or secret store, not in the repository or an agent prompt.

`--no-owner` drops `ALTER ... OWNER TO` statements, and `--no-privileges` drops `GRANT` and `REVOKE`. Both refer to roles that exist in the source and not in the copy, and both would fail when replayed by a non-superuser. The objects are then owned by the role that builds the template.

The [pg_dump documentation](https://www.postgresql.org/docs/current/app-pgdump.html) sets the version direction: pg_dump refuses to dump a server newer than its own major, and a dump is not guaranteed to load into an older server. Use a pg_dump at least as new as the source, and build the template on the same or a newer major. Recent pg_dump releases also write psql meta-commands (`\restrict` and `\unrestrict`) at the top and bottom of plain dumps; load them with an equally current psql.

## 3. Dump only the rows you need

Keep data in its own file so the schema can be reviewed and rebuilt on its own:

```bash
pg_dump "$SOURCE_URL" --data-only --no-owner --no-privileges -f data.sql
```

Add `--table` options to include only the tables a task needs, or write a short `fixtures.sql` with synthetic rows instead. A small fixture that reproduces the edge case is easier to review than thousands of copied rows.

A data-only dump includes `setval` calls, so sequences continue from the source's values. In our test, the next inserted customer got id 4 after three copied rows.

## 4. Build a template from the dump

The open-source [PGSandbox runner](https://github.com/LVTD-LLC/pgsandbox) builds a stopped PostgreSQL cluster once and copies it for each run. `build` runs each file in order, in a separate psql session, as the non-superuser `sandbox` role, and stops on the first error:

```bash
export PGBIN=/usr/lib/postgresql/17/bin
./pgsandbox build shop-v1-pg17 schema.sql data.sql
```

Put the source version and server major in the name. Templates cannot be rebuilt; a new dump needs a new name.

### The extension error, and the fix

If the source uses an extension, the dump contains:

```sql
CREATE EXTENSION IF NOT EXISTS pgcrypto WITH SCHEMA public;
COMMENT ON EXTENSION pgcrypto IS 'cryptographic functions';
```

The obvious build command adds `--extension pgcrypto`. That fails:

```text
psql:<stdin>:34: ERROR:  must be owner of extension pgcrypto
```

`--extension` creates the extension as the cluster superuser before your files run. The dump's `CREATE EXTENSION IF NOT EXISTS` then does nothing, and the `COMMENT ON EXTENSION` is refused because only the extension's owner may comment on it. The build stops and leaves no template behind.

Leave out `--extension` when you build from a dump. pgcrypto, citext, hstore and uuid-ossp are trusted extensions, so the dump's own `CREATE EXTENSION` succeeds as `sandbox`, which owns the database. The extension is then owned by `sandbox` and the comment applies. The server still needs the extension's package installed.

Do not reach for `--no-comments` to get past this error. It also removes table and column comments that tests or documentation may rely on.

## 5. Give every run its own copy

```bash
run=$(./pgsandbox create shop-v1-pg17 --ttl 900)   # prints {"id","url","expires"}
id=$(printf %s "$run" | jq -r .id)
trap './pgsandbox delete "$id"' EXIT
export DATABASE_URL=$(printf %s "$run" | jq -r .url)   # never log it
npm test
```

Each copy is an independent cluster on a private Unix socket with no TCP listener and a random password. The `sandbox` role is not a superuser and cannot run `CREATE DATABASE`. The `trap` deletes the copy whether the tests pass or fail, and the TTL removes it if the process dies first. See the [runner guide](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md) for the cron fallback.

A coding agent gets one copy per task and only that copy's URL. It can drop tables, rewrite rows and rerun a migration as often as it likes. The source and other copies are not affected, and a fresh copy is one command away.

## Verify the copy before trusting it

Check the things a dump can silently lose:

```sql
SELECT count(*) FROM orders;                                  -- expected rows
SELECT obj_description('public.orders'::regclass);            -- comments kept
SELECT e.extname, r.rolname FROM pg_extension e
  JOIN pg_roles r ON r.oid = e.extowner;                      -- extension owner
SELECT current_setting('server_version');                     -- template major
```

Then prove isolation once: change something in one copy, and confirm a second copy and the source are unchanged.

## What we tested

On December 21, 2026, with PostgreSQL 17.12 and the runner at commit 76a9353, we built a synthetic source with two tables, a foreign key with `ON DELETE CASCADE`, an index, a view, a table comment, a grant to a separate role and pgcrypto, then dumped it as above.

- `build --extension pgcrypto` with the schema dump failed with `must be owner of extension pgcrypto`, and no template was left.
- The same build without `--extension` succeeded. pgcrypto was owned by `sandbox`, `gen_random_uuid()` worked and the table comment was present.
- A build from the schema and data files produced two copies with 3 customers and 3 orders each. Deleting a customer in the first copy cascaded to 1 order there; the second copy and the source still had 3.
- The role was `sandbox` with `rolsuper = false`, and `CREATE DATABASE` was refused.
- Dumps made without `--no-owner` or without `--no-privileges` each stopped the build with `role "..." does not exist`.
- Both copies were deleted and no run directories remained.

This was one small synthetic database on one major. It is not a guarantee for every source, extension or dump option.

## Hosted copies

The hosted beta at pgsandbox.dev builds templates from SQL you submit to the [templates API](/docs/api) and runs PostgreSQL 13 to 18. It accepts plain SQL, not psql commands, so remove the `\restrict` and `\unrestrict` lines from a dump first. The beta takes requests up to 1 MiB, stores five templates and three live databases per account, and is for synthetic data only. We did not run the hosted path for this update. [Templates](/docs/templates) and [getting started](/docs/getting-started) cover setup.

## Common mistakes

| Mistake | Result | Fix |
| --- | --- | --- |
| Dump without `--no-owner` | `role "app_owner" does not exist` during build | Re-dump with `--no-owner` |
| Dump without `--no-privileges` | `role "app_reader" does not exist` at the first `GRANT` | Re-dump with `--no-privileges` |
| `--extension` plus a dump that creates it | `must be owner of extension` | Let the dump create the extension |
| Newer pg_dump than the build's psql | `\restrict` is not understood | Use the same or a newer client on the build host |
| One shared clone for all agents | Tasks see each other's changes | One copy per run from a template |
| Production rows in the template | Private data on CI disks and in agent context | Synthetic or masked rows only |

## FAQ

### Can I clone only the schema?

Yes. Build the template from `schema.sql` alone. Copies then have every table, index and constraint and no rows. Add a small fixture file when a test needs specific rows.

### Why not use `CREATE DATABASE ... TEMPLATE`?

It copies a database inside one cluster, needs `CREATEDB` and fails while anyone else is connected to the source. A dump moves between hosts and majors, drops owners and grants, and can be reviewed as a file.

### Should a coding agent connect to the source database?

No. Do the dump yourself, with credentials the agent never sees, and give the agent a copy. A copy it can break is more useful than a source it must be careful with.

### How do I refresh a template after the source changes?

Dump again and build under a new name, such as `shop-v2-pg17`. Delete the old template once nothing uses it.

### What is the difference between a clone and a branch?

A branch is managed by the database platform. Some providers share the parent's storage and data, and others start the branch empty. A copy from a template is an independent cluster you create and throw away. The [database branching guide](/blog/database-branching-vs-postgres-sandboxes) compares the providers, and [what is a database sandbox](/blog/what-is-database-sandbox) explains the model.
