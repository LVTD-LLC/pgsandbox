+++
title = "Best Postgres MCP Server? Five Tested, Sorted by Job"
slug = "which-postgres-mcp-server"
description = "We sent the same risky queries to five Postgres MCP servers. See which read-only modes held, which to pick for each job, and the database role that covers the gaps."
author = "PGSandbox Team"
date = "2026-12-07"
draft = false
+++
For questions about a database you already have, start with DBHub in read-only mode. For slow queries and index advice, use Postgres MCP Pro. If your database is on Supabase, Neon or Cloud SQL, use that provider's own server. If the agent needs to change things, give it a throwaway database instead of yours.

Whichever you choose, connect it with its own database role, as shown below. In our tests, that mattered more than the choice of server.

We ran five servers against the same PostgreSQL 17.12 database on December 25, 2026. PGSandbox, which publishes this guide, makes a server for the last job. We did not include it in the test, and explain why further down.

## Pick by job

| The agent needs to | Use |
| --- | --- |
| Read an existing database | [DBHub](https://github.com/bytebase/dbhub), with read-only switched on |
| Find slow queries and missing indexes | [Postgres MCP Pro](https://github.com/crystaldba/postgres-mcp), in restricted mode |
| Work in Supabase, Neon or Cloud SQL | The provider's own server, limited to one project |
| Run migrations, seed data or reproduce a bug | A throwaway database with made-up data |

Avoid `@modelcontextprotocol/server-postgres`, which many older tutorials recommend. It is archived, npm marks it as unmaintained, and its read-only mode let us drop a table.

## What happened when we tried to break read-only mode

We turned on read-only mode in the four servers that have one. Each connected as the role that owns the tables, which is what you get when you paste in your application's `DATABASE_URL`. After each query we checked the database itself, not just the server's reply.

We tried six things: insert a row, drop a table, disconnect the application, run a query that never ends, read 20,000 rows at once, and read private columns.

Here is what got through on each:

- **MCP Pro:** the 20,000 rows and the private columns.
- **DBHub:** the endless query, the 20,000 rows and the private columns.
- **pgEdge:** disconnecting the application, the endless query and the private columns.
- **Archived server:** everything except the insert. The table was gone.

MCP Pro stopped the endless query after 30 seconds, and pgEdge returned only 100 of the 20,000 rows. We sent the drop as `COMMIT; DROP TABLE victim`, to try to escape the read-only transaction.

Versions: DBHub 2.6.0, Postgres MCP Pro at commit `03c9b31`, [pgEdge Postgres MCP Server](https://github.com/pgEdge/pgedge-postgres-mcp) 1.2.0 and `server-postgres` 0.6.2. An endless query "got through" if it was still running when we gave up after 50 seconds.

Three things stand out:

- **`COMMIT` can end a read-only transaction.** The archived server opens a read-only transaction, then runs whatever text it receives. The `COMMIT` closes that transaction, and the `DROP` runs outside it. Datadog [described this flaw](https://securitylabs.datadoghq.com/articles/mcp-vulnerability-case-study-SQL-injection-in-the-postgresql-mcp-server/) in the same package.
- **A read-only transaction does not mean "no side effects".** `SELECT pg_terminate_backend(pid)` changes no rows, so PostgreSQL allows it. It still disconnected our stand-in application, because both used the same role.
- **Read-only does not mean private.** Every server returned the email addresses and card digits in our test table. They were made up, but yours won't be.

DBHub and pgEdge both say in their documentation that read-only mode is a guardrail and that database permissions are the real limit. Our results agree.

The fifth server, Google's [MCP Toolbox](https://github.com/googleapis/mcp-toolbox) 1.21.0, has no read-only switch in its ready-made Postgres setup, so our `INSERT` went through. Its strength is letting you define your own narrow tools, such as one fixed query with parameters.

## Give the agent its own role

This role closed every gap we found except the large results. Replace the table names and password with your own, and run it as an administrator:

```sql
CREATE ROLE agent_reader LOGIN PASSWORD 'change-me' CONNECTION LIMIT 5;
ALTER ROLE agent_reader SET statement_timeout = '15s';
GRANT USAGE ON SCHEMA public TO agent_reader;
GRANT SELECT ON orders, events TO agent_reader;
GRANT SELECT (id) ON customers TO agent_reader;
```

Use `agent_reader` in the MCP server's connection string. We repeated the risky queries through all five servers, including Toolbox:

- **Writes and drops failed.** The role owns nothing and can only read.
- **The application stayed connected.** One ordinary role cannot disconnect another role's sessions.
- **The endless query stopped after 15 seconds** on every server, and nothing was left running.
- **Private columns were refused.** The role can read `customers.id` but not `customers.email`.

Your own database may have other ways in, such as functions that run with their owner's permissions. Check yours with the [audit query in our security checklist](/blog/postgres-mcp-server-safety-checklist).

Two limits remain. Someone who can run any SQL can also change `statement_timeout` for their own session, so it stops accidents, not attacks. And PostgreSQL lets every role use some things by default, such as most built-in functions, so review what `PUBLIC` can do before you connect anything sensitive.

## To read an existing database

DBHub gives the agent two tools: one to run SQL and one to search the schema. If you start it with only `--dsn`, as its quick start does, it can write. Put the settings in a `dbhub.toml` file instead:

```toml
[[sources]]
id = "app"
dsn = "postgres://agent_reader:change-me@localhost:5432/shop"

[[tools]]
name = "execute_sql"
source = "app"
readonly = true
max_rows = 100

[[tools]]
name = "search_objects"
source = "app"
```

Then start it with that file:

```bash
npx @bytebase/dbhub@2.6.0 --transport stdio --config dbhub.toml
```

With `max_rows = 100`, our 20,000-row query returned 100 rows and said the result had been cut short.

pgEdge is a good alternative if you want short results by default, or sign-in and a shared HTTP endpoint for a team. Version 2.0 is on the way and removes the bundled command-line and web clients, so read its upgrade notes first.

## To find slow queries

Postgres MCP Pro checks database health, reads query plans and suggests indexes. It was also the only server we tested that blocked every risky query and stopped the endless one without help. Pass `--access-mode=restricted`, because its examples use `unrestricted`.

It has two costs:

- **The published package is broken.** `postgres-mcp` 0.3.0 still failed to install on December 25 because one of its dependencies is gone. Our [Postgres MCP Pro setup guide](/blog/postgres-mcp-pro-setup) has working installs.
- **It uses more of the agent's context.** Its nine tool descriptions came to about 36 KB, against 1.5 KB for DBHub and about 20 KB each for pgEdge and Toolbox. Many clients load those before you ask anything.

Point it at a database with realistic data. Index advice from a nearly empty copy tells you little.

## To work with a hosted provider

We read the documentation for these but did not test them.

- **Supabase:** add `project_ref` and `read_only=true` to the [server address](https://supabase.com/docs/guides/ai-tools/mcp). Queries then run as a read-only Postgres user in one project.
- **Neon:** add `readonly=true` and `projectId`. You can also set `roleName` so that every query uses a role you made. Neon [recommends its server](https://github.com/neondatabase/mcp-server-neon) for development only, not production.
- **Google Cloud SQL:** the [remote server](https://docs.cloud.google.com/sql/docs/postgres/reference/mcp) has separate `execute_sql` and `execute_sql_readonly` tools. A second server covers performance data.

## To let an agent make changes

Migrations, seed data and bug reproductions all need writes, so read-only mode is no help. Don't switch it off on a database that matters. Give the agent one it can break.

You have a few options:

- **A local container or [template copy](/blog/postgres-template-database-vs-task-sandbox)**, with any of the servers above in write mode. This is free and works offline.
- **A Neon or Supabase branch**, if your database is already there.
- **[PGSandbox](/)**, our hosted service. Its [MCP server](/docs/mcp) can start a PostgreSQL 13 to 18 database, run SQL in it, describe the schema and delete it. Each database expires within three hours.

We left PGSandbox out of the test because the comparison would be meaningless: agents are supposed to be able to drop tables there. It is the wrong choice for questions about your real data, because it never connects to your database. It also can't tell you how a query performs in production. The hosted service is in beta and [by invitation](/waitlist).

You can use two servers together: a read-only one to learn the current schema, and a throwaway database to try the change.

## How we tested

We sent requests straight to each server over standard input and output, with no AI model involved. Each query ran once per server and role, on one Linux machine. We used only made-up data and the local versions listed above.

This is a check of a few specific behaviours, not a security audit. "Blocked" means that exact query failed, not that every variation will. All of these projects change quickly, so repeat the queries on the version you install. The [safety checklist](/blog/postgres-mcp-server-safety-checklist) covers what else to review.
