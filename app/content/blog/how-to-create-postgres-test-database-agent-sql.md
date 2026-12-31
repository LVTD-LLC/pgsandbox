+++
title = "Create a Postgres Test Database That Matches Production"
slug = "how-to-create-postgres-test-database-agent-sql"
description = "Create a Postgres test database with production's login, locale and settings. Five differences a plain createdb hides, a query to compare two databases, and a safe reset."
author = "PGSandbox Team"
date = "2026-07-02"
draft = false
+++
To create a Postgres test database, run `createdb shop_test` and load your schema into it. That works, but the result can differ from production in ways that let broken code pass. The usual causes are the login your tests use, the sort order and the time zone.

This guide creates a test database that matches production on those points, then compares the two with one query. You need `psql` and a development server where you may create roles and databases.

*Published July 2, 2026. Rewritten December 31, 2026. Tested on PostgreSQL 17.12 and 18.7.*

## The quick version, and what it hides

This is what most setups come down to:

```bash
createdb quick_test
psql -d quick_test -v ON_ERROR_STOP=1 -f schema.sql -f seed.sql
```

If your schema has `GRANT` lines, the logins they name must exist first.

The [official Docker image](https://hub.docker.com/_/postgres) gets you to the same place: the user you name in `POSTGRES_USER` is created as a superuser.

We loaded one small schema into a database made this way, and into one set up like a production database. Then we ran the same queries on both:

| Query | Quick database, as superuser | Matched database, as the app's login |
| --- | --- | --- |
| Read a table whose migration forgot the `GRANT` | Works | `permission denied for table refunds` |
| List tenant 1's customers | Also returns tenant 2's | Tenant 1 only |
| Find `ÉMILE@example.com` with `lower(email)` | No rows | Found |
| Sort names | `Bob Mallory alice zoe Émile` | `alice Bob Émile zoe` |
| Count sign-ups per day | 1 and 4 | 2 and 2 |

The first two are the serious ones. A test suite that connects as a superuser cannot notice a missing grant or a broken row-level security policy, because [superusers skip both checks](https://www.postgresql.org/docs/current/ddl-rowsecurity.html).

The next two come from the locale. `createdb` copies the development server's own locale, and ours was `C`, which sorts by character code and only lowercases plain English letters. Yours may be `en_US.UTF-8`, the Docker image's default, and then these two rows can match production.

The last row comes from the time zone, which decides where one day ends. It counts five customers on the left and four on the right, because the left side includes the other tenant.

## Step 1: look at production

In `psql`, connected to production, run `\l shop` with your database's name. Note the encoding, the locale provider, and the collate, ctype and locale columns.

Then ask which login the application uses, and whether it owns its tables. Many small applications use one login for everything. If yours does, use one login in the test database too. The aim is to match production, not to improve on it.

## Step 2: create the logins and the database

This example has two logins. `shop_owner` runs migrations and owns the tables. `shop_app` is what the application uses.

```bash
createuser --pwprompt shop_owner
createuser --pwprompt shop_app

createdb --owner shop_owner --template template0 --encoding UTF8 \
  --locale-provider icu --icu-locale en-US --locale C.UTF-8 shop_test
```

Run these as an administrator of the development server. Replace the encoding and locale with the values from step 1:

- **ICU locale**, as above: `--locale-provider icu --icu-locale en-US`. Needs PostgreSQL 15 or newer.
- **Operating system locale**: `--locale en_US.UTF-8`, with no provider option. The server's operating system must have that locale installed.

`--template template0` is there because PostgreSQL only lets you [choose a different locale](https://www.postgresql.org/docs/current/app-createdb.html) when it copies the clean template.

`--pwprompt` asks you to choose a password for each login. If you must connect as `postgres` to get administrator rights, add `-U postgres`, or run these commands with `sudo -u postgres` on Debian and Ubuntu.

## Step 3: add extensions and settings

Do this part as an administrator as well:

```bash
psql -d shop_test -v ON_ERROR_STOP=1 <<'SQL'
CREATE EXTENSION citext;
ALTER DATABASE shop_test SET timezone = 'America/New_York';
ALTER ROLE shop_app IN DATABASE shop_test SET statement_timeout = '5s';
SQL
```

Copy the values from production. The two `SET` lines are easy to miss, because a schema dump leaves them out. `pg_dump --schema-only` printed neither of ours. With `--create` added, it printed both, along with the locale. This is part of the output:

```text
CREATE DATABASE shop_test WITH TEMPLATE = template0 ENCODING = 'UTF8' LOCALE_PROVIDER = icu LOCALE = 'C.UTF-8' ICU_LOCALE = 'en-US';
ALTER DATABASE shop_test SET "TimeZone" TO 'America/New_York';
ALTER ROLE shop_app IN DATABASE shop_test SET statement_timeout TO '5s';
```

So `pg_dump --schema-only --create shop | grep -E '^(CREATE|ALTER) (DATABASE|ROLE)'` is a quick way to read the settings from production without copying any rows. Use a login that can read every table, and a `pg_dump` at least as new as the server.

The dump leaves out settings made for a login across all databases, and those from `postgresql.conf` or a hosting provider's control panel. The comparison in step 5 shows the final value of each setting it lists, wherever it was set.

## Step 4: load the schema as the owner

```bash
psql -h localhost -U shop_owner -d shop_test -v ON_ERROR_STOP=1 -f schema.sql -f seed.sql
```

Load it as `shop_owner`, not as an administrator, so that the tables have the same owner as in production. If you use a migration tool, give it this login.

`schema.sql` stands for your own schema, including the `GRANT` lines that give `shop_app` access to each table. Keep `seed.sql` small and made up. [Generating realistic test data](/blog/generate-test-data-postgres) has a script to start from.

Then point the test suite at the application's login. Use the owner only if production does:

```bash
export DATABASE_URL='postgresql://shop_app:PASSWORD@localhost/shop_test'
```

Otherwise the owner is not a safe substitute. In our test `shop_owner` read all five customers, both tenants included, because table owners also skip row-level security unless you set `FORCE ROW LEVEL SECURITY`.

## Step 5: compare it with production

Save this as `compare.sql`. It reads the catalogs and settings, and changes nothing:

```sql
SELECT 'server version' AS item, current_setting('server_version') AS value
UNION ALL
SELECT 'encoding', pg_encoding_to_char(encoding) FROM pg_database WHERE datname = current_database()
UNION ALL
SELECT 'locale: ' || key, value
FROM pg_database d, jsonb_each_text(to_jsonb(d))
WHERE d.datname = current_database()
  AND key IN ('datlocprovider', 'datcollate', 'datctype', 'datlocale', 'daticulocale',
    'datcollversion')
UNION ALL
SELECT 'setting: ' || name, setting FROM pg_settings
WHERE name IN ('TimeZone', 'DateStyle', 'search_path', 'statement_timeout', 'lock_timeout',
  'idle_in_transaction_session_timeout', 'default_transaction_isolation', 'row_security',
  'shared_preload_libraries', 'max_prepared_transactions')
UNION ALL
SELECT 'extension: ' || extname, extversion FROM pg_extension
UNION ALL
SELECT 'login: ' || key, value
FROM pg_roles r, jsonb_each_text(to_jsonb(r))
WHERE r.rolname = current_user
  AND key IN ('rolsuper', 'rolbypassrls', 'rolcreatedb', 'rolcreaterole')
UNION ALL
SELECT 'login: tables owned', count(*)::text
FROM pg_class c JOIN pg_roles r ON r.oid = c.relowner
WHERE r.rolname = current_user AND c.relkind IN ('r', 'p')
UNION ALL
SELECT 'login: member of', coalesce(string_agg(r.rolname, ', ' ORDER BY r.rolname), 'none')
FROM pg_roles r
WHERE r.rolname <> current_user AND pg_has_role(current_user, r.oid, 'MEMBER')
  AND NOT (SELECT rolsuper FROM pg_roles WHERE rolname = current_user)
ORDER BY 1;
```

Add any other setting your code depends on to the list of names. Then run it on both databases with the application's login. `PRODUCTION_URL` is the application's own connection string for production:

```bash
psql "$PRODUCTION_URL" -XAt -F' | ' -f compare.sql > production.txt
psql "$DATABASE_URL" -XAt -F' | ' -f compare.sql > test.txt
diff production.txt test.txt
```

No output means they match on everything the query checks. Here is part of what we got for the quick database (`<`) against the matched one (`>`):

```text
< locale: datcollate | C
> locale: datcollate | C.UTF-8
< locale: datlocprovider | c
> locale: datlocprovider | i
< login: rolsuper | true
> login: rolsuper | false
< setting: TimeZone | UTC
> setting: TimeZone | America/New_York
< setting: statement_timeout | 0
> setting: statement_timeout | 5000
```

Three things to know when you read it:

- `datlocprovider` is `c` for the operating system's locale, `i` for ICU and `b` for PostgreSQL's own.
- Some settings, such as `shared_preload_libraries`, are hidden from ordinary logins. That line is missing for both databases if you use the same kind of login.
- Two servers can show the same locale name and still sort differently, if they ship different versions of it. On PostgreSQL 15 and newer, compare the `datcollversion` lines.

Not every difference needs fixing. A shorter timeout in tests may be deliberate. The point is to know.

## Step 6: make resets safe

Sooner or later a reset script runs against the wrong database. Put a check in front of anything that deletes data. Save this as `guard.sql`:

```sql
DO $$
BEGIN
  IF current_database() NOT LIKE '%\_test' THEN
    RAISE EXCEPTION 'refusing to reset %: its name does not end in _test', current_database();
  END IF;
END $$;
```

Run it in the same `psql` command as the reset. Connect as `shop_owner`, because `shop_app` has no right to `TRUNCATE`:

```bash
psql -h localhost -U shop_owner -d shop_test -X -v ON_ERROR_STOP=1 -f guard.sql -f reset.sql
```

On a database called `postgres`, ours stopped with `refusing to reset postgres` and exit code 3, before the next command ran. Without `ON_ERROR_STOP=1`, `psql` would carry on to the reset.

What belongs in `reset.sql` depends on your tests. We [timed four ways to reset a database](/blog/reset-postgres-database-between-tests). For many copies of the same starting state, make a [template database](/blog/postgres-template-database-vs-task-sandbox). Copies do not keep the settings from step 3, so set them again on each one.

To remove everything:

```bash
dropdb --if-exists quick_test
dropdb --force shop_test
dropuser shop_app
dropuser shop_owner
```

## When a coding agent writes the SQL

The same setup works, with one more rule: give the agent only the `shop_app` connection string. It can then change rows in the test database, but it cannot create databases or turn row-level security off.

Two limits apply. If your policies read a setting such as `app.tenant_id`, the agent can change that setting and see any tenant, so do not treat them as a barrier against it. And all of this needs a server that asks for passwords. Some local installs let anyone on the machine log in as `postgres`. The errors it sees are also the errors production would give.

Also check what else that login can reach on the server. By default, any login can connect to every database. [Limit a user to one database](/blog/per-sandbox-postgres-roles-coding-agents) shows how to close that.

[PGSandbox](/), which publishes this guide, gives each test run or agent task its own temporary PostgreSQL server, copied from a template you build. It is in beta and [by invitation](/waitlist), for made-up data only. It does not match production by itself: you get one login, which owns the tables it creates, and names sort by character code, as in the quick database above. Set the time zone and timeouts yourself, and use the method on this page when tenant policies or sort order matter.

## Common errors

| Error | Cause | Fix |
| --- | --- | --- |
| `permission denied to create database` | Your login lacks `CREATEDB` | Run `createdb` as an administrator |
| `new collation ... is incompatible` | The database was copied from `template1` | Add `--template template0` |
| `invalid LC_COLLATE locale name` | The operating system lacks that locale | Install it, or use ICU if production does |
| `permission denied for table` | A grant is missing | Fix the migration, because production needs it too |
| `database ... is being accessed by other users` | A connection is still open | `dropdb --force` |

## What we tested

On December 31, 2026 we took the commands and SQL from this page and ran them on new PostgreSQL 17.12 and 18.7 servers on Linux. The query in step 5 also ran on 14.25. We ran `pg_dump` against 17.12 only. The schema had two tables and five customers. Both databases were on the same server, so "production" here means a database configured the way steps 2 and 3 describe.

We tested password logins on 17.12. We did not test operating system locales such as `en_US.UTF-8`, the Docker image, managed providers or the hosted PGSandbox service. What we say about those comes from their documentation or, for PGSandbox, its source code.
