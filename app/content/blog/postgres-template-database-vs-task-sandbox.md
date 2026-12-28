+++
title = "Postgres Template Databases: Create, Copy and Update One"
slug = "postgres-template-database-vs-task-sandbox"
description = "Create a Postgres template database, copy it, and see what the copy leaves out. Tested commands, the errors you will meet, and when to copy a whole cluster instead."
author = "PGSandbox Team"
date = "2026-07-05"
draft = false
+++
A Postgres template database is a database that `CREATE DATABASE` copies to make a new one. Any database can be the source. To use your own, load its schema and seed data, close it to connections, then run `CREATE DATABASE shop_test TEMPLATE shop_tpl`.

The copy has every table, row, index and extension. It does not have the source's owner, database settings or `CONNECT` rules, and nobody may be connected to the source while you copy. Those two facts cause most of the trouble.

*Published July 5, 2026. Rewritten December 24, 2026. Tested on PostgreSQL 17.12.*

## template0 and template1

Every server starts with two templates:

| Database | What it is for |
| --- | --- |
| `template1` | The default source. Anything you add to it appears in every database created later. |
| `template0` | A clean original. It refuses connections, so it stays unchanged. |

We created the `citext` extension and a table called `junk` in `template1`. The next plain `CREATE DATABASE` contained both. A database made with `TEMPLATE template0` contained neither.

Use `template0` in two cases:

- **Restoring a dump.** With an `orders` table left in `template1`, our restore into a new database failed with `relation "orders" already exists`. The same dump loaded cleanly into a copy of `template0`.
- **Changing the encoding or locale.** PostgreSQL allows this [only when copying `template0`](https://www.postgresql.org/docs/current/sql-createdatabase.html).

It is safer to leave `template1` alone and create your own template under its own name.

## Create your own template

Create the database as the role that will use it, so the tables belong to that role. Here that role is `app`:

```bash
createdb --owner app shop_tpl_v1
psql -U app -d shop_tpl_v1 -v ON_ERROR_STOP=1 -f schema.sql -f seed.sql
psql -d postgres -v ON_ERROR_STOP=1 \
  -c 'ALTER DATABASE shop_tpl_v1 WITH ALLOW_CONNECTIONS false' \
  -c 'ALTER DATABASE shop_tpl_v1 WITH IS_TEMPLATE true'
```

Then copy it as often as you like:

```bash
createdb --owner app --template shop_tpl_v1 shop_test_1
createdb --owner app --template shop_tpl_v1 shop_test_2
```

The two flags do different jobs:

- **`ALLOW_CONNECTIONS false`** keeps new sessions out, so nobody changes the template or blocks a copy. It does not disconnect sessions that are already there.
- **`IS_TEMPLATE true`** lets any role with `CREATEDB` copy it. Without the flag, only its owner or a superuser can. It also protects the template from `DROP DATABASE`.

You do not need `IS_TEMPLATE` just to copy a database you own.

## What the copy leaves out

We set up a template with one of everything, copied it as a superuser and compared the two:

| Copied | Not copied |
| --- | --- |
| Tables, rows, indexes, views, extensions | The database owner |
| Unlogged tables with their rows | `ALTER DATABASE ... SET` settings |
| Sequence positions | `ALTER ROLE ... IN DATABASE` settings |
| Owners and grants on tables | Grants on the database, such as `CONNECT` |
| Default privileges, publications, large objects | Connection limit, comment, `IS_TEMPLATE` |
| Planner statistics from `ANALYZE` | Activity counters, replication slots |

The right-hand column has two traps.

**A locked-down template makes open copies.** We ran `REVOKE CONNECT ... FROM PUBLIC` on the template. The copy went back to the default, which lets every role connect. Repeat the `REVOKE` on each copy if you rely on it.

**A timeout disappears.** The template had `statement_timeout` set to five seconds. The copy had none. Put settings like this in a script that runs after every copy.

### You can own the copy and still not read it

The owner of the new database is whoever ran `CREATE DATABASE`. The tables inside keep their old owner. In our test a superuser had created the tables, and `app` made a copy of its own:

```text
ERROR:  42501: permission denied for table orders
```

That is why the setup above loads the schema with `-U app`.

## Fix "source database is being accessed by other users"

```text
ERROR:  55006: source database "shop_tpl" is being accessed by other users
DETAIL:  There is 1 other session using the database.
```

One open session on the source is enough. An idle connection pool counts, and so does a forgotten `psql`. We got the same error with both copy strategies, `WAL_LOG` and `FILE_COPY`.

PostgreSQL does not fail straight away. In our tests it waited five seconds for the session to leave. When the session ended within that time, the copy went ahead. So a test suite that is oddly slow to create databases may have a session that keeps coming and going.

To clear the source, close it first and then disconnect whoever is left:

```sql
ALTER DATABASE shop_tpl WITH ALLOW_CONNECTIONS false;

SELECT pg_terminate_backend(pid)
FROM pg_stat_activity
WHERE datname = 'shop_tpl';
```

You need both steps. After the first one alone, our open session stayed connected and the copy still failed. Do not run this on a database that people are using. To copy a live database, [dump and restore it](/blog/how-to-clone-postgres-database-sandbox) instead.

The same error naming `template1` means somebody is connected to `template1`. Close that session, or add `TEMPLATE template0`.

## Update a template

Copies are independent. When we added a column to one database, the others did not change, and there is no command to refresh them.

So do not edit a template in place. Build the next version beside it, point new copies at `shop_tpl_v2`, and drop the old one when nothing uses it:

```bash
psql -d postgres -v ON_ERROR_STOP=1 \
  -c 'ALTER DATABASE shop_tpl_v1 WITH IS_TEMPLATE false' \
  -c 'DROP DATABASE shop_tpl_v1'
```

Skip the first command and PostgreSQL answers `cannot drop a template database`, even with `FORCE`. Copies you already made keep working after the template is gone.

A name built from a hash of your migration and seed files works well in CI: same files, same template; any change, a new one.

## Common errors

| Error | Cause | Fix |
| --- | --- | --- |
| `source database ... is being accessed by other users` | A session is open on the source | Close it to connections, then end the session |
| `permission denied to copy database` | You are not the owner and it is not marked as a template | `IS_TEMPLATE true`, or copy as the owner |
| `permission denied to create database` | The role lacks `CREATEDB` | Grant it, or create the copy from an admin script |
| `cannot drop a template database` | `IS_TEMPLATE` is on | Turn it off first |
| `new encoding ... is incompatible` | The source uses another encoding | Copy `template0` |
| `cannot run inside a transaction block` | `CREATE DATABASE` ran after `BEGIN` | Turn on autocommit in your client |

## Template database or a separate sandbox?

A template database gives each test its own data. Everything else on the server is still shared.

| | Copy of a template database | Copy of a whole cluster |
| --- | --- | --- |
| Tables and rows | Separate | Separate |
| Roles and passwords | Shared | Separate |
| Server settings, connection limit | Shared | Separate |
| Needs `CREATEDB` | Yes | No, the test role never creates databases |
| Speed | Faster: one database is copied | Slower: a new server starts |
| Cleanup | You drop it | You delete it, or it expires |

Choose a template database when you trust the code and want a fresh copy for each test. Our [timings for four ways to reset a test database](/blog/reset-postgres-database-between-tests) show what each copy costs.

Choose a separate cluster when the work might create roles, change settings or use up connections. Coding agents and parallel CI jobs often do. Giving an agent `CREATEDB` on a shared server also lets it create databases there without limit, and the default `CONNECT` rule lets it reach the others.

PGSandbox works at the cluster level. You build a template once from your SQL files, and each run gets its own PostgreSQL server that is deleted within three hours. There are two ways to use it:

- **Hosted**, by [invitation](/waitlist) during the beta. Agents start databases through the [MCP server](/docs/mcp), and CI uses the [API](/docs/api).
- **On your own Linux machine**, with the free, open-source [runner](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md):

```bash
./pgsandbox build shop-v1 schema.sql seed.sql
run=$(./pgsandbox create shop-v1 --ttl 900)
id=$(jq -r .id <<<"$run")
trap './pgsandbox delete "$id"' EXIT
export DATABASE_URL=$(jq -r .url <<<"$run")   # never log it
npm test
```

You can also use both: one cluster per job, and [a fast reset](/blog/reset-postgres-database-between-tests) between the tests inside it. Template databases do not work inside a runner copy, because its role cannot create databases.

## FAQ

### Is a template database linked to its copies?

No. It is a full copy made at that moment. Later changes to either one do not reach the other.

### Can I use a production database as a template?

It is possible on the same server and usually a bad idea. You would have to disconnect every user first, and the copy would hold real customer data. Build the template from your migrations and [synthetic rows](/blog/generate-test-data-postgres).

### Can several copies be made at the same time?

Yes. We started eight copies of one template at once and all eight succeeded. Sessions on the source block a copy. Other copies do not.

### Can I copy a template to another server?

No. `CREATE DATABASE` works within one server. Use `pg_dump` and `pg_restore` to move a database between servers.

## How we tested

On December 24, 2026, we ran every command on this page on PostgreSQL 17.12 on Linux, in a throwaway cluster, except the npm line. The cluster example ran on the PGSandbox runner. We did not test other PostgreSQL versions or the hosted service for this guide. The rules for `template0`, `CREATEDB` and `IS_TEMPLATE` also match the [PostgreSQL documentation](https://www.postgresql.org/docs/current/manage-ag-templatedbs.html).
