+++
title = "Postgres: Create a User and Database, Limited to That Database"
slug = "per-sandbox-postgres-roles-coding-agents"
description = "GRANT ALL PRIVILEGES ON DATABASE does not give access to tables, and every login can open other databases. Tested SQL for a Postgres user limited to one database."
author = "PGSandbox Team"
date = "2026-07-16"
draft = false
+++
To give an application its own database, make its login the owner, then stop every other login from connecting. Run this as an administrator:

```sql
CREATE ROLE shop_app LOGIN PASSWORD 'change-me';
CREATE DATABASE shop OWNER shop_app;
REVOKE CONNECT ON DATABASE shop FROM PUBLIC;
```

That keeps other ordinary logins out of `shop`. It does not keep `shop_app` out of your other databases. For that, each of them needs the same `REVOKE`, because PostgreSQL lets every login connect to every new database.

Two commands that look right do much less than their names suggest. We ran all of this on PostgreSQL 14, 17 and 18.

## GRANT ALL PRIVILEGES ON DATABASE does not include the tables

This is the command many people try first:

```sql
GRANT ALL PRIVILEGES ON DATABASE shop TO shop_worker;
```

It covers the database itself: connecting, creating schemas and creating temporary tables. It says nothing about the tables inside. With only that grant, our test login got:

| Action | PostgreSQL 14 | PostgreSQL 17 and 18 |
| --- | --- | --- |
| Read an existing table | Refused | Refused |
| Create a table in `public` | Worked | Refused |
| Create a schema | Worked | Worked |

The errors were `permission denied for table orders` and `permission denied for schema public`. The second one is common after an upgrade: PostgreSQL 15 [stopped letting every login create tables in `public`](https://www.postgresql.org/docs/release/15.0/). Databases carried over from an older version keep their old setting.

## Which setup do you need?

- **The login runs migrations and uses the data.** Make it the owner, as at the top of this page. This is the simplest choice for a new application or a test database.
- **The login only reads and writes rows.** Leave ownership alone and grant access to the tables, as below.
- **The login only reads.** Use a [narrower login for reading](/blog/postgres-mcp-server-safety-checklist), which also covers views and functions that leak more than you expect.

Making a login the owner of a database that already has tables is not enough. On PostgreSQL 17 and 18 the new owner still could not read a table that another role had created, but it could drop it. Change the owner of the tables too, or use grants.

## Give a user access to an existing database

Here `shop_app` owns the tables, and `shop_worker` should read and write rows without being able to change the tables. Connect to `shop` as an administrator:

```sql
CREATE ROLE shop_worker LOGIN PASSWORD 'change-me';

GRANT CONNECT ON DATABASE shop TO shop_worker;
GRANT USAGE ON SCHEMA public TO shop_worker;
GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO shop_worker;
GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO shop_worker;

ALTER DEFAULT PRIVILEGES FOR ROLE shop_app IN SCHEMA public
  GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO shop_worker;
ALTER DEFAULT PRIVILEGES FOR ROLE shop_app IN SCHEMA public
  GRANT USAGE, SELECT ON SEQUENCES TO shop_worker;
```

Two parts are easy to miss:

- **Sequences.** Without that grant, inserting into a table with a `serial` column fails with `permission denied for sequence`. Identity columns do not need it.
- **Tables you add later.** `ALL TABLES` means the tables that exist now. The `ALTER DEFAULT PRIVILEGES` lines cover new ones, but only those created by the role you name. Use the role that runs your migrations.

On PostgreSQL 14 or older, or a database upgraded from one, also run `REVOKE CREATE ON SCHEMA public FROM PUBLIC`. Otherwise `shop_worker` can still create tables. If the owner needs to create tables there, run `GRANT CREATE ON SCHEMA public TO shop_app` as well.

## Keep the user out of your other databases

It is tempting to write `REVOKE CONNECT ON DATABASE billing FROM shop_app`. PostgreSQL accepts it, and nothing changes: in our test, `shop_app` could still open `billing`. The permission belongs to `PUBLIC`, which means every login, so that is where you have to remove it.

First see who can open what:

```sql
SELECT r.rolname, d.datname
FROM pg_roles r CROSS JOIN pg_database d
WHERE r.rolcanlogin AND NOT r.rolsuper AND d.datallowconn
  AND has_database_privilege(r.oid, d.oid, 'CONNECT')
ORDER BY r.rolname, d.datname;
```

Then close a database, and let in by name the logins that need it:

```sql
REVOKE CONNECT ON DATABASE billing FROM PUBLIC;
GRANT CONNECT ON DATABASE billing TO billing_app;
```

**Do the grants together with the revoke, or a running application will fail the next time it connects.** The owner of a database keeps its access.

After this, `shop_app` got `permission denied for database "billing"`. Four limits to know:

- **Open connections stay open.** The check happens only when a login connects.
- **New databases start open again.** Closing `template1` first does not help, because a new database does not copy those permissions. Put the `REVOKE` in whatever creates your databases.
- **The names stay visible.** A login can still list every database on the server.
- **Superusers ignore all of this.**

If you control the server's `pg_hba.conf`, two lines keep a login to one database, including databases you create later:

```text
host  shop  shop_app  all  scram-sha-256
host  all   shop_app  all  reject
```

PostgreSQL uses the first line that matches, so put these above any broader rule, then reload the configuration. They cover network connections; `local` lines do the same for Unix sockets. Managed providers often don't let you edit this file.

## "must be able to SET ROLE" when creating the database

On a managed service, your administrator login is usually not a superuser. `CREATE DATABASE shop OWNER shop_app` can then fail with `must be able to SET ROLE "shop_app"`, or `must be member of role "shop_app"` on older versions.

Grant yourself the role, then try again:

```sql
GRANT shop_app TO CURRENT_USER;
```

We reproduced both errors and the fix with an ordinary role that can create roles and databases, not on a particular provider.

## Remove the user and the database

`DROP ROLE` fails while the login owns anything: `role "shop_app" cannot be dropped because some objects depend on it`. If the database is going away too, drop it first:

```sql
DROP DATABASE shop WITH (FORCE);
DROP ROLE shop_worker;
DROP ROLE shop_app;
```

`FORCE` disconnects anyone still using the database. This deletes all its data.

To keep the database and remove only the login, connect to `shop` and hand its objects to another role first. `new_owner` stands for a role you already have:

```sql
REASSIGN OWNED BY shop_app TO new_owner;
DROP OWNED BY shop_app;
DROP ROLE shop_app;
```

The order matters. `DROP OWNED` removes leftover permissions, but it also deletes anything the login still owns. If the login has objects or permissions in several databases, run the first two lines in each one.

## One login per test run or coding agent

The same recipe works for temporary databases: a new login and database for each run, both dropped afterwards. An agent can then break its own tables and nobody else's.

What they still share is the server. Every login can see the names of the other databases and roles, and one heavy query slows down everyone. If that matters, use a separate PostgreSQL server for each run instead.

A container does that locally. [PGSandbox](/), which publishes this guide, does it as a service: each database is its own PostgreSQL server, deleted within three hours, and a coding agent can [start one over MCP](/docs/mcp). It is in beta and [by invitation](/waitlist). Use made-up data only.

If the difference between a user and a role is still unclear, read [ROLE vs USER](/blog/postgres-role-vs-user-agent-access). In short, a user is a role that can log in.

## What we tested

On December 27, 2026 we ran every SQL block on this page on new PostgreSQL 14.25, 17.12 and 18.7 servers, and checked each result by connecting as the restricted login. The `pg_hba.conf` lines were tested over a local network connection with passwords.

We did not test managed providers, connection poolers, or servers upgraded from an older version. The PostgreSQL manual lists [every privilege and its default](https://www.postgresql.org/docs/current/ddl-priv.html).
