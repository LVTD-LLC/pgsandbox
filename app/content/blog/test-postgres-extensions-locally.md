+++
title = "How to Test PostgreSQL Extensions as a Non-Superuser"
slug = "test-postgres-extensions-locally"
description = "Test a PostgreSQL extension the way your app will use it. Tested commands for trusted and superuser-only extensions, a proof script, and fixes for the \"permission denied to create extension\" errors."
author = "PGSandbox Team"
date = "2026-07-19"
draft = false
+++
To test a PostgreSQL extension, install it in a disposable database, connect as the same kind of role your application uses, and assert three things: the installed version, the role's privileges and the one behavior your code depends on. Testing as `postgres` proves less than it seems, because a superuser can install and run things your application cannot.

The first question is whether the extension is trusted. Trusted extensions can be installed by an ordinary role that may create objects in the database. The rest need a superuser, and some also need a server restart. That decides how you set up the test.

*Published July 19, 2026. Updated December 22, 2026.*

## Check whether the extension is available and trusted

```sql
SELECT name, version, trusted, superuser
FROM pg_available_extension_versions
WHERE name IN ('pg_trgm', 'pg_stat_statements')
ORDER BY name, version;
```

No rows means the extension's files are not installed on that server. Install its operating system package first; SQL cannot do that. The [catalog documentation](https://www.postgresql.org/docs/current/view-pg-available-extension-versions.html) describes each column.

- `trusted = true`: a role with `CREATE` on the database can install it.
- `trusted = false` and `superuser = true`: only a superuser can install it.

On Debian's PostgreSQL 17.12, these are the common ones:

| Trusted | Superuser only |
| --- | --- |
| btree_gin, btree_gist, citext, fuzzystrmatch, hstore, intarray, ltree, pg_trgm, pgcrypto, tablefunc, unaccent, uuid-ossp | dblink, file_fdw, pageinspect, pg_buffercache, pg_stat_statements, postgres_fdw |

Check the server you deploy to as well. Managed providers often have their own rules for who can install what, so a local result does not settle that question.

## Fix the CREATE EXTENSION error you got

The hint tells the two permission errors apart. The first line is almost the same in both.

| Message | Meaning | Fix |
| --- | --- | --- |
| `Must have CREATE privilege on current database to create this extension.` | The extension is trusted; the role lacks a grant | `GRANT CREATE ON DATABASE app TO migrator;` |
| `Must be superuser to create this extension.` | The extension is not trusted | Have an administrator install it before migrations run |
| `extension "vector" is not available` | The files are missing from the server | Install the package for that PostgreSQL major |
| `must be loaded via "shared_preload_libraries"` | It is installed but not loaded at startup | Set the parameter and restart |

Do not make the application role a superuser to get past the second error. The migration will then pass in tests and fail wherever the role is ordinary, which is usually production.

## Test a trusted extension

This example uses pg_trgm for fuzzy product search. Put the extension, the table and the index in one file, `products.sql`:

```sql
CREATE EXTENSION pg_trgm;

CREATE TABLE products (
  id   bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  name text NOT NULL
);
CREATE INDEX products_name_trgm_idx ON products USING gin (name gin_trgm_ops);

INSERT INTO products (name)
VALUES ('postgres sandbox'), ('garden hose'), ('postgres sandboxes');
```

The open-source [PGSandbox runner](https://github.com/LVTD-LLC/pgsandbox) runs that file as `sandbox`, a role that owns the database but is not a superuser. If the extension needs more than that, the build fails here and leaves no template:

```bash
export PGBIN=/usr/lib/postgresql/17/bin
./pgsandbox build products-v1-pg17 products.sql

run=$(./pgsandbox create products-v1-pg17 --ttl 900)
id=$(printf %s "$run" | jq -r .id)
trap './pgsandbox delete "$id"' EXIT
export DATABASE_URL=$(printf %s "$run" | jq -r .url)   # never log it

psql "$DATABASE_URL" -X -v ON_ERROR_STOP=1 -f proof.sql
```

The runner also has an `--extension` option, which installs as superuser before your files run. It accepts only pgcrypto, citext, hstore and uuid-ossp. For pg_trgm and other trusted extensions, use `CREATE EXTENSION` in your own SQL as above. That is also the better test, because it exercises the statement your migration will run.

### The proof script

`proof.sql` fails with a non-zero exit code if any assumption is wrong:

```sql
DO $$
BEGIN
  IF (SELECT extversion FROM pg_extension WHERE extname = 'pg_trgm')
     IS DISTINCT FROM '1.6' THEN
    RAISE EXCEPTION 'pg_trgm 1.6 is not installed';
  END IF;

  IF (SELECT rolsuper FROM pg_roles WHERE rolname = current_user) THEN
    RAISE EXCEPTION 'test is running as a superuser';
  END IF;

  IF (SELECT array_agg(name ORDER BY name)
      FROM products WHERE name % 'postgres sandbx')
     IS DISTINCT FROM ARRAY['postgres sandbox', 'postgres sandboxes'] THEN
    RAISE EXCEPTION 'fuzzy match returned the wrong products';
  END IF;
END $$;
```

Replace the last check with the function, operator or type your application uses. The version check matters because `CREATE EXTENSION IF NOT EXISTS` accepts whatever version is already there. Set the expected version to the one in production.

### Check that the index can be used

On a three-row table PostgreSQL will normally choose a sequential scan, which says nothing about the index. Turn that option off for one transaction:

```sql
BEGIN;
SET LOCAL enable_seqscan = off;
EXPLAIN (COSTS OFF) SELECT name FROM products WHERE name ILIKE '%sandbox%';
ROLLBACK;
```

A `Bitmap Index Scan on products_name_trgm_idx` shows that the operator class supports the query. It does not show that the index is faster on your data. That needs realistic row counts, as covered in [reviewing agent SQL with EXPLAIN](/blog/postgres-explain-plan-agent-sql).

## Test an extension that needs a superuser

The runner will not install these, on purpose. Its build runs your SQL as an ordinary role, and there is no option to add server settings. The hosted beta has a fixed list too: pgcrypto, uuid-ossp, hstore, citext, pg_trgm and btree_gist.

Use a throwaway cluster that you administer. This script starts one with pg_stat_statements preloaded, installs the extension as `postgres`, tests as `app` and removes everything on exit:

```bash
#!/usr/bin/env bash
set -eu
export PATH=/usr/lib/postgresql/17/bin:$PATH
dir=$(mktemp -d /tmp/pgx.XXXXXX)
trap 'pg_ctl -D "$dir/data" -m fast -w stop >/dev/null; rm -rf "$dir"' EXIT

initdb -D "$dir/data" -U postgres -A trust --no-locale --encoding=UTF8 >/dev/null
pg_ctl -D "$dir/data" -l "$dir/log" -w start >/dev/null \
  -o "-k $dir -c listen_addresses= -c shared_preload_libraries=pg_stat_statements"
export PGHOST=$dir PGUSER=postgres PGDATABASE=postgres

psql -X -v ON_ERROR_STOP=1 <<'SQL'
CREATE ROLE app LOGIN;
CREATE EXTENSION pg_stat_statements;
SQL

PGUSER=app psql -X -v ON_ERROR_STOP=1 \
  -c 'SELECT count(*) >= 0 AS readable FROM pg_stat_statements'
```

Run it as a normal Linux user, since `initdb` refuses to run as root. The cluster has no TCP listener and its socket sits in a directory only you can open. It uses `trust` authentication, so do not hand it to untrusted code.

Leave out the preload setting and `CREATE EXTENSION` still succeeds. The query then fails with `pg_stat_statements must be loaded via "shared_preload_libraries"`. A test that stops at installation would have passed.

The split between the two roles is the point. An administrator installs, the application only uses. If your migrations contain `CREATE EXTENSION` for one of these, move that line into the provisioning step.

## Who owns a trusted extension

When an ordinary role installs a trusted extension, that role owns the extension, but the functions and operators inside it belong to the bootstrap superuser. The [CREATE EXTENSION documentation](https://www.postgresql.org/docs/current/sql-createextension.html) spells this out: the installing role can drop the extension but cannot modify the objects in it.

Two consequences for tests:

- Dropping is possible. `DROP EXTENSION pg_trgm` is refused while the index depends on it, and `DROP EXTENSION pg_trgm CASCADE` removes the index without asking again. Review any migration containing that `CASCADE`.
- A database dump may include `COMMENT ON EXTENSION`, which only the owner can run. The [clone guide](/blog/how-to-clone-postgres-database-sandbox) shows the resulting error and how to avoid it.

## What we tested

On December 22, 2026, with PostgreSQL 17.12 on Debian and the runner at commit 76a9353:

- Building with `CREATE EXTENSION` in the SQL file worked for pg_trgm and btree_gist. pg_trgm was owned by `sandbox`.
- pg_stat_statements, postgres_fdw, dblink, file_fdw and pageinspect each stopped the build with `Must be superuser to create this extension`.
- `--extension pg_trgm` was rejected as an invalid choice.
- The proof script passed on two copies. After `DROP EXTENSION pg_trgm CASCADE` in the first, it failed there with exit code 3 and still passed in the second.
- In the throwaway cluster, a role without `CREATE` on the database got the first hint in the table above, and the same command worked after the grant.
- pg_stat_statements was readable by `app` with the preload setting and failed without it.

We did not test pgvector, because its package was not on the test host, or the hosted service. The [pgvector control file](https://github.com/pgvector/pgvector/blob/master/vector.control) did not mark it as trusted when we checked, so plan for a superuser to install it.

## FAQ

### How do I list installed PostgreSQL extensions?

Run `\dx` in psql, or `SELECT extname, extversion FROM pg_extension;` from any client. Both show only the current database. Use `pg_available_extensions` for what could be installed.

### Are extensions installed per database or per server?

Both, in two steps. The package puts files on the server once. `CREATE EXTENSION` then registers the extension in one database, so every new database needs it again unless its template already has it.

### Should a migration run CREATE EXTENSION?

Yes for a trusted extension, if the migration role has `CREATE` on the database in every environment. For anything else, install it during provisioning and have the migration assume it exists.

### How do I test an extension upgrade?

Install the old version with `CREATE EXTENSION name VERSION 'x'`, add data that uses it, run `ALTER EXTENSION name UPDATE`, then run the same proof script with the new version number. Update scripts have to exist on the server for that path.

### Can a coding agent run these tests?

Yes. Give it the URL of one [disposable copy](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md) and the proof script. It can drop the extension or break the schema, and the next copy starts clean. The [runner guide](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md) shows how to build one from your own migrations.
