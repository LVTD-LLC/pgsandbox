+++
title = "How to Test PostgreSQL Extension Upgrades Safely"
slug = "test-postgres-extension-upgrades"
description = "Test a PostgreSQL extension upgrade before production: build a database at the old version, run ALTER EXTENSION ... UPDATE TO in a throwaway copy, assert behavior, and compare with a fresh target."
author = "PGSandbox Team"
date = "2026-07-20"
draft = false
+++
To test a PostgreSQL extension upgrade safely, start from a database that has the old extension version, run `ALTER EXTENSION name UPDATE TO 'target'` in a throwaway copy of it, and assert the new version and the application behavior you depend on. Then compare the result with a database created directly at the target version, and throw both away.

This guide walks through that test with a real update path on PostgreSQL 17: `hstore` 1.7 to 1.8. With the [PGSandbox runner](https://github.com/LVTD-LLC/pgsandbox), each starting state becomes its own versioned template, so every test run gets a fresh copy of it.

## Why `ALTER EXTENSION UPDATE` alone proves little

PostgreSQL's [`ALTER EXTENSION` reference](https://www.postgresql.org/docs/current/sql-alterextension.html) defines the command:

```sql
ALTER EXTENSION extension_name UPDATE [TO new_version];
```

The extension must ship an update script, or a chain of scripts, from the installed version to the requested one. Without `TO`, PostgreSQL targets the `default_version` in the extension's control file, which changes when packages change. The caller must own the extension.

A successful command shows that one transition worked in one database. It does not show that:

- your application still works against the new extension objects;
- the upgraded database matches a database created at the target version;
- the update works from every starting version you have deployed;
- you can go back if something breaks.

The earlier guide to [testing PostgreSQL extensions locally](/blog/test-postgres-extensions-locally/) covers installing and exercising an extension. Upgrade testing adds a state transition, and the transition needs evidence of its own.

## Inspect versions and the update path first

Three catalog queries answer three different questions:

```sql
-- What is installed in this database?
SELECT extname, extversion FROM pg_extension WHERE extname = 'hstore';

-- Which versions can this server see?
SELECT version, installed, superuser, trusted
FROM pg_available_extension_versions
WHERE name = 'hstore'
ORDER BY version;

-- Which route will PostgreSQL take between versions?
SELECT source, target, path
FROM pg_extension_update_paths('hstore')
WHERE source = '1.4' AND target = '1.8';
```

On the PostgreSQL 17 packages we tested, the server sees `hstore` 1.4 through 1.8, all marked `trusted`. The path query returned:

```text
 source | target |          path
--------+--------+-------------------------
 1.4    | 1.8    | 1.4--1.5--1.6--1.7--1.8
```

The reference docs for [`pg_extension`](https://www.postgresql.org/docs/current/catalog-pg-extension.html), [`pg_available_extension_versions`](https://www.postgresql.org/docs/current/view-pg-available-extension-versions.html) and [`pg_extension_update_paths()`](https://www.postgresql.org/docs/current/extend-extensions.html) describe each one. Three rules matter for testing:

- **Visible is not reachable.** A version can appear in `pg_available_extension_versions` while the path from your installed version is `NULL`.
- **Labels are not semantic versions.** PostgreSQL picks the route with the fewest scripts. The [extension packaging docs](https://www.postgresql.org/docs/current/extend-extensions.html) warn that a downgrade script can end up inside a shorter route to a later version. Record the exact `path` before you run the update.
- **Each starting version is its own test.** A passing 1.7 to 1.8 run says nothing about 1.5 to 1.8, because PostgreSQL may take a different chain.

## The example: hstore 1.7 to 1.8

The `hstore--1.7--1.8.sql` script that ships with PostgreSQL 17 does two things an application can notice:

- It adds a subscript handler, so `attrs['color']` works on an `hstore` column.
- It drops the long-deprecated `@` and `~` operators for `hstore`. Code that still uses them breaks after the update. `@>` and `<@` remain.

## Build a template at the old version

The runner builds a stopped PostgreSQL cluster once per template, and template names are versioned: a name cannot be rebuilt, so a different extension version gets a different name. That fits upgrade testing well. Each starting state you need becomes a separate template, for example `shop-hstore17-v1` for the old version and `shop-hstore18-v1` for the target.

The runner's `--extension` flag creates the extension at its default version, as superuser, before your SQL files run. For an older version, skip the flag and request the version in your first build file:

```sql
-- sql/001_hstore_1_7.sql
CREATE EXTENSION hstore VERSION '1.7';
```

Build files run as the non-superuser `sandbox` role, which owns the `postgres` database. That works here because `hstore` is a trusted extension: PostgreSQL lets a non-superuser with `CREATE` privilege on the database install it. An untrusted extension would fail at this step. In that case, use a server package that provides the old version as its default, and build with `--extension`.

Then add the application schema and a small synthetic fixture:

```sql
-- sql/002_schema.sql
CREATE TABLE product (
  id    bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  attrs hstore NOT NULL
);
INSERT INTO product (attrs) VALUES ('color=>red, size=>M'), ('color=>blue');
```

Build the template once:

```bash
export PGBIN=/usr/lib/postgresql/17/bin
./pgsandbox build shop-hstore17-v1 sql/001_hstore_1_7.sql sql/002_schema.sql
```

`hstore` ships only a 1.4 base script, so `CREATE EXTENSION hstore VERSION '1.7'` installs 1.4 and runs the update scripts up to 1.7. PostgreSQL does this on its own. A synthetic old-version database is useful, but it does not reproduce drift in a long-lived production database. Use a sanitized restore when that history matters, and never load production data or secrets into a test template.

The [runner guide](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md) covers build order in more detail.

## Run the update in a copy and assert

Put the assertions in a SQL file and pin the target version:

```sql
-- sql/check_hstore_upgrade.sql
\set ON_ERROR_STOP on
DO $$
BEGIN
  IF (SELECT extversion FROM pg_extension WHERE extname = 'hstore') <> '1.7' THEN
    RAISE EXCEPTION 'expected hstore 1.7 before the update';
  END IF;
END $$;

ALTER EXTENSION hstore UPDATE TO '1.8';

DO $$
BEGIN
  IF (SELECT extversion FROM pg_extension WHERE extname = 'hstore') <> '1.8' THEN
    RAISE EXCEPTION 'hstore did not reach 1.8';
  END IF;
  IF (SELECT attrs['color'] FROM product WHERE id = 1) IS DISTINCT FROM 'red' THEN
    RAISE EXCEPTION 'subscript read failed after update';
  END IF;
  IF EXISTS (SELECT 1 FROM pg_operator
             WHERE oprname IN ('@', '~') AND oprleft = 'hstore'::regtype) THEN
    RAISE EXCEPTION 'deprecated hstore operators still present';
  END IF;
END $$;
```

Each run gets its own copy of the template and deletes it on exit:

```bash
run=$(./pgsandbox create shop-hstore17-v1 --ttl 900)
id=$(jq -r .id <<<"$run")
trap './pgsandbox delete "$id"' EXIT
export DATABASE_URL=$(jq -r .url <<<"$run")    # never log it

psql -X "$DATABASE_URL" -f sql/check_hstore_upgrade.sql
npm test                                        # your app's own suite, same DATABASE_URL
```

`create` copies the stopped template cluster, starts a private PostgreSQL on a Unix socket, and prints JSON with `id`, `url` and `expires`. The update changes only that copy. The template stays at 1.7, so the next run starts from the same state.

Here is what we saw in a copy before and after the update:

| Check | Before (1.7) | After (1.8) |
| --- | --- | --- |
| `extversion` | 1.7 | 1.8 |
| `SELECT attrs['color'] FROM product` | `ERROR: cannot subscript type hstore because it does not support subscripting` | `red`, `blue` |
| `hstore` operators named `@` or `~` | 2 | 0 |
| `attrs @> 'color=>red'` | 1 row | 1 row |

The check script passed and the `trap` removed the run. The subscript error before the update shows the fixture really started at the old behavior.

## Compare with a database created at the target version

An update can finish without errors and still leave different objects than a fresh install of the target version. Build a second template at the target, here with the runner's default `hstore`:

```bash
./pgsandbox build shop-hstore18-v1 sql/002_schema.sql --extension hstore
```

Then run the same query in both copies. It lists every object that belongs to the extension and hashes the list:

```sql
SELECT md5(string_agg(d, E'\n' ORDER BY d)) AS members_md5, count(*)
FROM (
  SELECT pg_describe_object(classid, objid, objsubid) AS d
  FROM pg_depend
  WHERE refclassid = 'pg_extension'::regclass
    AND refobjid = (SELECT oid FROM pg_extension WHERE extname = 'hstore')
    AND deptype = 'e'
) s;
```

In our run, the upgraded copy and the fresh 1.8 copy both reported 95 member objects with the same hash. When the hashes differ, compare the two sorted lists and explain every line before you ship.

Two caveats:

- `CREATE EXTENSION ... VERSION` may itself follow update scripts. For `hstore`, the "fresh" 1.8 lane also goes through 1.4 to 1.8, so it is a second route, not an independent one. It is a true standalone install only when the package ships a `name--target.sql` script.
- Member names do not prove behavior. Run the same application assertions in both lanes.

## Match extension ownership to production

Who owns the extension decides who can update it. The two templates above differ in a way that matters:

- In `shop-hstore17-v1`, the `sandbox` role created the trusted extension, so `sandbox` owns it and can run `ALTER EXTENSION`.
- In `shop-hstore18-v1`, `--extension` created it as superuser, so `postgres` owns it. In a copy of that template, `ALTER EXTENSION hstore UPDATE` as `sandbox` failed with `must be owner of extension hstore`.

Build the old-version template the way production was built. If your migration role does not own the extension in production, the update belongs in a separate platform step, and the test should not pass just because the test role happens to own it. A run's login role is never a superuser and cannot `CREATE DATABASE`, so the copy will not hide a privilege gap behind admin rights.

## Test recovery, not just the happy path

PostgreSQL runs extension scripts [inside a transaction](https://www.postgresql.org/docs/current/extend-extensions.html), so a failed update does not commit partial changes. You can see this in a copy:

```sql
BEGIN;
ALTER EXTENSION hstore UPDATE TO '1.8';
SELECT extversion FROM pg_extension WHERE extname = 'hstore';  -- 1.8
ROLLBACK;
SELECT extversion FROM pg_extension WHERE extname = 'hstore';  -- 1.7
```

After a commit, there is no general undo. A downgrade exists only if the extension author shipped one, and `hstore` does not. Trying it after the update returns:

```text
ERROR:  extension "hstore" has no update path from version "1.8" to version "1.7"
```

Without a downgrade path, recovery means restoring a backup, and that has its own catch. `pg_dump` records `CREATE EXTENSION` rather than the extension's objects, so the restore target needs support files that can create the dumped version. Rehearse the restore against a fresh copy instead of assuming it works.

## Keep major-version upgrades separate

A PostgreSQL major upgrade is a different layer. The [`pg_upgrade` documentation](https://www.postgresql.org/docs/current/pgupgrade.html) says matching extension shared objects must be installed for the new server and that SQL-level extension updates may still be needed afterwards. Test the server upgrade, the extension update and the application migration as separate steps.

The runner builds templates with the server binaries in `PGBIN`, and its CI covers PostgreSQL 13 to 18. A template is tied to one major version, so give each major its own template name, for example `shop-hstore17-pg16-v1` and `shop-hstore17-pg17-v1`.

## Hosted option and limits

If you would rather not run PostgreSQL yourself, the hosted beta at pgsandbox.dev provides databases through the `./pg-cloud` wrapper from the same repo:

```bash
./pg-cloud --version 17 --extension hstore -- psql -c 'select version()'
./pg-cloud --template orders-v1 --ttl 900 -- npm test
```

The wrapper sets `DATABASE_URL` for the child command and asks for deletion even when tests fail. Hosted templates are created from plain SQL through the [API](/docs/api). Beta limits apply: 3 live databases, 5 stored templates, 320 MiB of temporary storage per cluster, and a fixed extension list (pgcrypto, uuid-ossp, hstore, citext, pg_trgm, btree_gist). We have not tested old-version pinning on the hosted service, so the runner is the tested route for the workflow above.

Know the runner's limits before you adopt it:

- It runs on Linux, as a non-root user, under one trusted account. It is not built for untrusted tenants or untrusted code.
- `--extension` accepts only pgcrypto, citext, hstore and uuid-ossp, and the server packages must be installed. All four are trusted in recent PostgreSQL, which is why the `CREATE EXTENSION ... VERSION` build step above works.
- Runs expire after a TTL (default three hours, maximum 10800 seconds). Add a `reap` cron entry as a fallback, as the [runner guide](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md) describes. Templates persist.
- The hosted [MCP server](/docs/mcp) can start databases for an agent, but this test needs an old extension version pinned, which we have only tested on the runner. Give a trusted agent a short-lived connection from there.

## Checklist

Before rolling out an extension update:

1. Record the installed version, the visible versions and the exact update `path` for each deployed starting version.
2. Build one template per starting version, with extension ownership that matches production.
3. In a fresh copy, assert the old behavior, run `ALTER EXTENSION ... UPDATE TO` with a pinned target, then assert the new version and application behavior.
4. Compare the extension's member objects with a database created at the target version, and explain any difference.
5. Check for a downgrade path. If there is none, rehearse a restore.
6. Delete every run. A `trap` on exit handles this, and the TTL catches the rest.

To try the runner on your machine, a shared worker or a CI host, follow the [runner guide](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md).

## Frequently asked questions

### How do I upgrade a PostgreSQL extension?

Run `ALTER EXTENSION name UPDATE TO 'target_version'` as the extension's owner. The installed package must provide an update script or chain of scripts from your current version.

### Can I roll back an extension upgrade?

Before commit, yes: the update runs in a transaction. After commit, only if the extension ships a downgrade script or you have a tested backup and the matching extension files to restore it.

*Tested on 2026-12-18 with the PGSandbox runner on PostgreSQL 17.12 and the `hstore` 1.4 to 1.8 scripts shipped in its contrib package.*
