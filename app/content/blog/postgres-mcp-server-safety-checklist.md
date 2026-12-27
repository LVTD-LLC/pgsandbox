+++
title = "Postgres MCP Server Security Checklist, With a SQL Audit"
slug = "postgres-mcp-server-safety-checklist"
description = "Our read-only Postgres user deleted a row. Run one query to see what your agent's login can really change, read and reach, then close each gap."
author = "PGSandbox Team"
date = "2026-06-29"
draft = false
+++
The most important thing to secure is the database login you give the MCP server. Whatever that login can do, assume the agent can do too. The server's read-only switch is a useful second layer, but it is not the boundary.

"Read-only" logins are often less restricted than they look. We made one with the usual recipe, and it still deleted an order, read customers' email addresses and connected to a second database.

The query below lists what a login can actually do. Run it before you connect an agent.

## The short checklist

1. Give the agent its own login, never your application's or an administrator's.
2. Run the audit query as that login and explain every line it returns.
3. Turn on the server's read-only mode as well.
4. Limit how long a query can run and how many rows come back.
5. Pin the server's version, and review its list of tools when you upgrade.
6. Keep manual approval on for tool calls, especially if the data includes text written by strangers.
7. When the agent needs to change things, give it a throwaway database.

## The usual read-only user is not quite read-only

Most guides create a login like this:

```sql
CREATE ROLE readonly_user LOGIN PASSWORD 'change-me';
GRANT CONNECT ON DATABASE shop TO readonly_user;
GRANT USAGE ON SCHEMA public TO readonly_user;
GRANT SELECT ON ALL TABLES IN SCHEMA public TO readonly_user;
```

We tried it on a small test shop. A direct `INSERT` was refused, as you would hope. These all worked:

- **`SELECT cancel_order(1)` deleted an order.** The function was marked `SECURITY DEFINER`, so it ran with its owner's permissions. PostgreSQL lets every login call a new function unless you say otherwise.
- **`SELECT email FROM order_contacts` returned email addresses.** `ALL TABLES` includes views, and a view normally reads its tables with the view owner's permissions. Hiding the column in `customers` would not have helped.
- **The login could open the `billing` database on the same server.** PostgreSQL lets every login connect to every new database by default. It still needs permission to read the tables inside.
- **On PostgreSQL 14, it could create tables in `public`.** Version 15 [removed that default](https://www.postgresql.org/docs/release/15.0/), but a database upgraded from an older version can keep it.

The PostgreSQL manual lists [what every login gets by default](https://www.postgresql.org/docs/current/ddl-priv.html).

## Audit the login with one query

Connect as the agent's login, not as an administrator, and run this. It only reads PostgreSQL's own catalogs, so it changes nothing.

```sql
WITH rel AS (
  SELECT c.oid, c.relkind, c.relowner, format('%I.%I', n.nspname, c.relname) AS name
  FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
  WHERE c.relkind IN ('r', 'p', 'v', 'm', 'f')
    AND n.nspname <> 'information_schema' AND n.nspname !~ '^pg_'
    AND has_schema_privilege(n.oid, 'USAGE')
), finding(check_name, item) AS (
  SELECT '1 powerful role attribute', a.name
  FROM pg_roles r, LATERAL (VALUES
    ('superuser', r.rolsuper), ('create databases', r.rolcreatedb),
    ('create roles', r.rolcreaterole), ('replication', r.rolreplication),
    ('ignores row security', r.rolbypassrls)) AS a(name, is_set)
  WHERE r.rolname = current_user AND a.is_set
  UNION ALL
  SELECT '2 member of another role', rolname FROM pg_roles
  WHERE rolname <> current_user AND pg_has_role(oid, 'MEMBER')
  UNION ALL
  SELECT '3 can change table', name FROM rel
  WHERE pg_has_role(relowner, 'USAGE')
     OR has_table_privilege(oid, 'INSERT, UPDATE, DELETE, TRUNCATE')
     OR has_any_column_privilege(oid, 'INSERT, UPDATE')
  UNION ALL
  SELECT '4 can create objects in schema', nspname FROM pg_namespace
  WHERE nspname !~ '^pg_' AND has_schema_privilege(oid, 'CREATE')
  UNION ALL
  SELECT '5 can run function as its owner',
         format('%s (owner %s)', p.oid::regprocedure, pg_get_userbyid(p.proowner))
  FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace
  WHERE p.prosecdef AND n.nspname <> 'information_schema' AND n.nspname !~ '^pg_'
    AND has_schema_privilege(n.oid, 'USAGE') AND has_function_privilege(p.oid, 'EXECUTE')
  UNION ALL
  SELECT '6 can connect to another database', datname FROM pg_database
  WHERE datallowconn AND datname <> current_database()
    AND has_database_privilege(oid, 'CONNECT')
  UNION ALL
  SELECT '7 no statement timeout', 'queries can run forever'
  WHERE current_setting('statement_timeout') = '0'
  UNION ALL
  SELECT '8 can read', name
         || CASE WHEN relkind = 'v' THEN ' (view)' ELSE '' END
         || CASE WHEN has_table_privilege(oid, 'SELECT') THEN '' ELSE ' (some columns)' END
  FROM rel
  WHERE has_any_column_privilege(oid, 'SELECT')
)
SELECT check_name, item FROM finding ORDER BY check_name, item;
```

It also runs through an MCP server, so you can paste it into your agent and check the exact connection it uses. It worked in DBHub's read-only mode and in Postgres MCP Pro's restricted mode.

For the login above, PostgreSQL 17 returned:

```text
5 can run function as its owner | cancel_order(integer) (owner app_owner)
6 can connect to another database | billing
6 can connect to another database | postgres
6 can connect to another database | template1
7 no statement timeout | queries can run forever
8 can read | public.customers
8 can read | public.order_contacts (view)
8 can read | public.orders
```

## What to do about each line

- **1, powerful role attribute.** Stop. Use a different login.
- **2, member of another role.** The login can use that role's permissions. `pg_read_all_data` reads every table, including ones you add later.
- **3, can change table.** Expected only in a throwaway database. If you see your application's tables, you have probably used the application's login.
- **4, can create objects in schema.** Run `REVOKE CREATE ON SCHEMA public FROM PUBLIC`, after checking that nothing else relies on it.
- **5, can run function as its owner.** Read each function. If it changes data or returns private data, take away the default access as shown below.
- **6, can connect to another database.** `postgres` and `template1` are normal and usually empty. Anything else deserves a question. Here is how to [limit a login to one database](/blog/per-sandbox-postgres-roles-coding-agents).
- **7, no statement timeout.** Set one. The login can change it for its own session, so it catches accidents rather than attacks.
- **8, can read.** Read this list as if you were about to publish it. Whatever is here can end up in a chat transcript or a pull request.

## A narrower login

Name the tables the agent needs, and use column lists where a table mixes private and ordinary data. Run this as an administrator:

```sql
CREATE ROLE agent_reader LOGIN PASSWORD 'change-me' CONNECTION LIMIT 5;
ALTER ROLE agent_reader SET statement_timeout = '15s';
GRANT USAGE ON SCHEMA public TO agent_reader;
GRANT SELECT ON orders TO agent_reader;
GRANT SELECT (id) ON customers TO agent_reader;
```

This fixes the view and the timeout, but not the defaults that apply to every login. Close those separately:

```sql
REVOKE EXECUTE ON FUNCTION cancel_order(integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION cancel_order(integer) TO app_owner;
REVOKE CONNECT ON DATABASE billing FROM PUBLIC;
```

**These affect every login, not just the agent's.** First find out which other logins call the function or use that database, and grant access to each by name. Try it on a copy before production.

To stop the same gap reopening, change the default for functions your application's login creates later:

```sql
ALTER DEFAULT PRIVILEGES FOR ROLE app_owner
  REVOKE EXECUTE ON FUNCTIONS FROM PUBLIC;
```

After these changes, the audit on PostgreSQL 17 listed only `postgres`, `template1`, `orders` and some columns of `customers`. Calling the function and connecting to `billing` both failed with a permission error.

## Then turn on the server's read-only mode

It catches things a login can miss. With the original, looser login:

- **DBHub** in read-only mode refused `cancel_order`, because PostgreSQL blocks deletes inside a read-only transaction.
- **Postgres MCP Pro** in restricted mode refused the call before it reached the database.
- **Both returned the email addresses.** Read-only mode does not make anything private.
- **With read-only mode off, both deleted the order.**

You want both layers because read-only modes can fail. An archived reference server let us [drop a table from read-only mode](/blog/which-postgres-mcp-server). That guide compares five servers and shows how to cap the number of rows DBHub returns.

## Assume the data can talk to the agent

A support ticket or a customer's name can contain instructions, and the agent may follow them. Supabase [describes an attack](https://supabase.com/docs/guides/ai-tools/mcp#security-risks) where a ticket tells the agent to read a private table and paste the result into a public reply.

No database permission prevents that completely. You can limit the damage:

- Leave private columns out of the login's reach, so there is less to leak.
- Avoid giving the same agent session private data, text from strangers and a way to send messages out.
- Read each tool call before you approve it.

## When the agent needs to write

Don't loosen the login on a database that matters. Migrations, seed data and bug reproductions belong in a copy that you can delete, filled with made-up data.

A local container works well and is free. [PGSandbox](/), which publishes this guide, is a hosted option: its [MCP server](/docs/mcp) starts a PostgreSQL database that expires within three hours, and never connects to yours. It is in beta and [by invitation](/waitlist).

The audit will report far more in a throwaway database, because the agent is supposed to own everything there. Lines 1 and 6 are still worth reading.

## What we tested, and what the audit misses

On December 26, 2026 we ran the logins and the audit on PostgreSQL 14.25, 17.12 and 18.7, with made-up data. The MCP checks used PostgreSQL 17.12 with DBHub 2.7.0 and Postgres MCP Pro at commit `03c9b31`. We sent requests to the servers directly, with no AI model involved.

The audit shows permissions inside one database. It does not check:

- other databases on the server, so run it in each one the login can open
- row-level security rules, foreign servers, sequences or large objects
- what extensions allow, or what their functions do
- network access, backups, or the MCP server's own code

A short result means fewer ways in. It does not prove the setup is safe.
