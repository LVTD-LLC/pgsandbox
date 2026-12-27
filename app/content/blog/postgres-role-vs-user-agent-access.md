+++
title = "PostgreSQL ROLE vs USER: What LOGIN Changes for Agent and Test Access"
slug = "postgres-role-vs-user-agent-access"
description = "PostgreSQL users and roles are the same object. Learn what LOGIN changes, when to use NOLOGIN roles, and how to give a coding agent or test run a narrow database identity."
author = "PGSandbox Team"
date = "2026-07-17"
draft = false
+++
In PostgreSQL, a user and a role are the same kind of object. `CREATE USER` is `CREATE ROLE` with `LOGIN` turned on by default, and that is the only difference. What decides how much a credential can do is its attributes, memberships and ownership, not which command created it.

For a coding agent or a test run, the useful questions are therefore narrower than "role or user?":

- Can this role log in?
- Does it carry privileges for other roles?
- Does it own the objects the task needs to change?
- Does it hold any cluster-wide authority, such as `SUPERUSER`, `CREATEDB` or `CREATEROLE`?

The short recommendation: give the agent a `LOGIN` role that owns the disposable database it works in, with no superuser, database-creation or role-creation rights. Keep that cluster-level authority with whatever creates and deletes the database.

## PostgreSQL ROLE vs USER at a glance

PostgreSQL has used one unified role model since version 8.1. The [database roles documentation](https://www.postgresql.org/docs/current/user-manag.html) says a role can act as a database user, a group of users, or both, depending on how it is set up.

| Question | `CREATE ROLE agent_task` | `CREATE USER agent_task` |
| --- | --- | --- |
| Underlying catalog object | Role | Role |
| Can log in by default? | No (`NOLOGIN`) | Yes (`LOGIN`) |
| Can own objects? | Yes | Yes |
| Can receive privileges or memberships? | Yes | Yes |
| Can act as a group role? | Yes | Yes, though the name suggests an identity |

The [`CREATE USER` reference](https://www.postgresql.org/docs/current/sql-createuser.html) defines it as an alternative spelling of `CREATE ROLE` that assumes `LOGIN`. [`CREATE ROLE`](https://www.postgresql.org/docs/current/sql-createrole.html) assumes `NOLOGIN` unless you add it.

These two statements create equivalent login identities:

```sql
CREATE USER agent_task PASSWORD 'use-a-generated-secret';

CREATE ROLE agent_task LOGIN PASSWORD 'use-a-generated-secret';
```

In infrastructure code the second form is usually clearer, because the login capability is written out. A reviewer does not have to remember the default attached to the word `USER`.

## What makes a PostgreSQL role a user?

The `LOGIN` attribute. It lets a role be the initial identity for a client connection, and the [`pg_roles` view](https://www.postgresql.org/docs/current/view-pg-roles.html) exposes it as `rolcanlogin`.

On PostgreSQL 17.12, creating one role each way shows the default directly:

```sql
CREATE ROLE r_role;
CREATE USER r_user;

SELECT rolname, rolcanlogin FROM pg_roles
WHERE rolname IN ('r_role', 'r_user');
--  r_role | f
--  r_user | t
```

A connection attempt as `r_role` fails with `FATAL: role "r_role" is not permitted to log in`.

A password does not make a role a user, and a user does not need a password. A `LOGIN` role can authenticate through any method that `pg_hba.conf` allows, such as peer or certificate authentication.

That gives you two building blocks:

```sql
CREATE ROLE agent_task LOGIN PASSWORD 'generated-secret';
CREATE ROLE migration_writer NOLOGIN;
GRANT migration_writer TO agent_task;
```

`agent_task` is an identity. `migration_writer` is a privilege bundle. The [role membership documentation](https://www.postgresql.org/docs/current/role-membership.html) describes two ways a member uses it: with `INHERIT`, the member gets ordinary object privileges automatically; with `SET`, the session can run `SET ROLE migration_writer`. On PostgreSQL 16 and later both options are recorded per membership in `pg_auth_members`, and in our test the grant above produced `inherit_option = t` and `set_option = t`.

That flexibility pays off in long-lived applications. In a disposable database, a second role usually adds a membership graph without improving the boundary: one login role can be both identity and owner for the life of a task.

## Use three axes instead of the user-versus-role label

The `ROLE` versus `USER` vocabulary hides the decisions that set real authority. Classify each credential on three independent axes.

1. **Authentication identity.** Can a client start a session as this role? If so it needs `LOGIN` and a path through `pg_hba.conf`. An agent's connection string must name a login role.
2. **Privilege carrier.** Does the role collect privileges that other roles inherit or assume? Shared read, write or migration capabilities usually belong on `NOLOGIN` roles, and every membership edge becomes part of the access review.
3. **Object owner.** Does the role own the database, schemas or tables? The [privileges documentation](https://www.postgresql.org/docs/current/ddl-priv.html) notes that owners can alter or drop their objects, which is stronger than any ordinary grant. Ownership should follow the lifecycle of the work.

One role can sit on all three axes at once. PostgreSQL does not enforce a split between "users" and "roles", so audits that assume one are harder than they need to be.

| Role design | Login | Shared membership | Owns task database | When it fits |
| --- | --- | --- | --- | --- |
| Disposable sandbox identity | Yes | Usually none | Yes | One agent or test run needs full migration authority inside throwaway state |
| Read-only inspection identity | Yes | Optional read role | No | An agent may look at approved shared data but not change it |
| Shared capability role | No | Granted to login roles | Maybe selected objects | Several stable identities need the same reviewed privileges |
| Lifecycle admin | Yes, or a local operator path | Broad | Creates and deletes resources | Provisioning only, never the routine task credential |

`CREATE USER` can produce the first, second or fourth design. `CREATE ROLE` can produce all four. Attributes, memberships and ownership decide the risk.

## How to inspect users and roles

Use `pg_roles` for access reviews. It lists every role, including non-login ones, and shows the attributes that matter:

```sql
SELECT rolname, rolcanlogin, rolsuper, rolcreatedb,
       rolcreaterole, rolreplication, rolbypassrls
FROM pg_roles
WHERE rolname !~ '^pg_'
ORDER BY rolname;
```

[`pg_user`](https://www.postgresql.org/docs/current/view-pg-user.html) is an older, user-oriented view with columns such as `usename`, `usesuper` and `usecreatedb`. It only shows roles that can log in, so it cannot replace `pg_roles` when you need to see privilege-carrier roles as well.

Inside a session, check both identities:

```sql
SELECT session_user, current_user, current_database();
```

The [system information functions](https://www.postgresql.org/docs/current/functions-info.html) define `session_user` as the role that connected and `current_user` as the role whose privileges are in effect. They differ after `SET ROLE` or inside a `SECURITY DEFINER` function. If your workflow allows role switching, record both.

## How PGSandbox gives an agent or test a role

[PGSandbox](/docs/welcome/) takes the disposable-identity row of the table above and adds a cluster boundary. Each run gets its own PostgreSQL cluster, copied from a template you build once. Inside that cluster, your code connects as a non-superuser login role called `sandbox`, which owns the `postgres` database.

The open-source [runner](https://github.com/LVTD-LLC/pgsandbox) is a single script. The flow looks like this:

```bash
export PGBIN=/usr/lib/postgresql/17/bin
./pgsandbox build orders-v1 migrations/*.sql seed.sql --extension pgcrypto   # once per template version
run=$(./pgsandbox create orders-v1 --ttl 900)   # prints JSON {"id","url","expires"}
id=$(jq -r .id <<<"$run")
trap './pgsandbox delete "$id"' EXIT
export DATABASE_URL=$(jq -r .url <<<"$run")     # never log it
npm test
```

A few details matter for the role model:

- **Template objects are owned by `sandbox`.** `build` runs each SQL file as the `sandbox` role, so tables created by your migrations belong to the same role your tests connect as. Extensions are created first, as superuser, from a short allowed list. See the [runner guide](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md).
- **Each run gets a new password.** `create` sets a random SCRAM password for `sandbox` and starts the cluster with no TCP listener, only a private Unix socket. The URL it prints is the credential, so keep it out of logs.
- **Cleanup removes the whole cluster.** `delete` stops and removes the run, and a timer deletes it at its TTL deadline even if nobody calls `delete`. The TTL ranges from 1 second to three hours. The [runner guide](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md) covers scheduling the fallback cleanup.

### What the `sandbox` role can and cannot do

We created a run from a small template on PostgreSQL 17.12 and queried `pg_roles` as the connected role:

| Attribute | Value for `sandbox` | Meaning |
| --- | --- | --- |
| `rolcanlogin` | true | It is a user: your code connects as it |
| `rolsuper` | false | No superuser bypass |
| `rolcreatedb` | false | Cannot create databases |
| `rolcreaterole` | false | Cannot create or change roles |
| `rolreplication`, `rolbypassrls` | false | No replication or row-level security bypass |
| Owns `postgres` database | true | Full DDL authority over its own database |

In the same session, `CREATE DATABASE scratch` failed with `permission denied to create database`, and `CREATE ROLE helper` failed with `permission denied to create role`. `SET ROLE postgres` was refused. Creating and dropping a table worked, as it should for the database owner.

So the agent can run migrations, create schemas and break things inside its database. It cannot create more databases, mint new roles or act as the cluster superuser.

### Check the role in your own run

Save this as `task-role.sql`:

```sql
SELECT session_user,
       current_user,
       r.rolcanlogin,
       r.rolsuper,
       r.rolcreatedb,
       r.rolcreaterole,
       d.datdba = r.oid AS owns_db
FROM pg_roles AS r
JOIN pg_database AS d ON d.datname = current_database()
WHERE r.rolname = current_user;
```

Then run it against a fresh copy:

```bash
run=$(./pgsandbox create orders-v1 --ttl 900)
id=$(jq -r .id <<<"$run")
trap './pgsandbox delete "$id"' EXIT
psql "$(jq -r .url <<<"$run")" -X -v ON_ERROR_STOP=1 -f task-role.sql
```

Expect one row: `sandbox`, `sandbox`, `t`, `f`, `f`, `f`, `t`. The connection is a login role that owns its database and holds none of the three cluster-level attributes.

### Why a cluster per run changes the role question

All PostgreSQL roles are cluster-wide. On a shared server, a per-task role that owns one database still exists in every database, and keeping it out of the others depends on `CONNECT` privileges, `pg_hba.conf` and grants. Our guide to [limiting a Postgres user to one database](/blog/per-sandbox-postgres-roles-coding-agents) has the tested SQL.

A cluster per run removes most of that work. There are no other tenants' databases in the cluster to reach, and cluster-level settings are isolated per run. The fixed role name `sandbox` is safe to reuse because each cluster has its own copy of it.

### Limits

- The runner is Linux only and is built for one trusted account. It is not a boundary against untrusted code or tenants. Use synthetic data, never production data or secrets.
- The runner accepts the extensions `pgcrypto`, `citext`, `hstore` and `uuid-ossp`.
- There is also a hosted beta. The `./pg-cloud` wrapper creates a database, sets `DATABASE_URL` for a child command and requests deletion afterwards. It has beta limits, including 3 live databases per account, and running databases may be lost during maintenance. See the [API docs](/docs/api/).
- The hosted service also has an [MCP server](/docs/mcp). An agent can use it to build a template, start a database, run SQL in it and delete it.

## Common PostgreSQL ROLE vs USER mistakes

### Choosing `CREATE USER` because it sounds more restricted

It is not. It creates a role with `LOGIN`. Write the attributes you mean, or check `pg_roles` after creation, instead of trusting the noun.

### Giving capability roles `LOGIN`

A shared privilege bundle does not need to authenticate. Keep it `NOLOGIN`, grant it on purpose, and review the `INHERIT` and `SET` options of each membership.

### Assuming role attributes are inherited

`LOGIN`, `SUPERUSER`, `CREATEDB` and `CREATEROLE` are special attributes, not ordinary privileges, and membership does not pass them on through inheritance. What matters is whether a session can `SET ROLE` to a role that has them.

### Handing the agent the admin connection

No naming convention fixes an overpowered credential. The [Postgres MCP server safety checklist](/blog/postgres-mcp-server-safety-checklist/) covers this in more detail. Keep provisioning authority with the tool that creates the database, and give the agent only the connection it needs for the task.

## A credential policy you can copy

```text
Treat every PostgreSQL user as a role with attributes. Agent and test
credentials must be LOGIN roles with no SUPERUSER, CREATEDB, CREATEROLE,
REPLICATION or BYPASSRLS. A writable agent role may own only its disposable
database. Reusable privilege bundles must be separate NOLOGIN roles, with every
membership reviewed for INHERIT and SET. Keep the provisioning credential away
from task SQL, and delete the disposable database when the task ends.
```

## Frequently asked questions

### Are PostgreSQL roles and users the same?

Yes. PostgreSQL has one role object that can act as a user, a group, or both. A role with `LOGIN` is what PostgreSQL commonly calls a user. `CREATE USER` is shorthand for `CREATE ROLE ... LOGIN`.

### Should I use CREATE USER or CREATE ROLE?

Either can create the same login identity. `CREATE ROLE app_name LOGIN` is more explicit in infrastructure code. Security comes from attributes, memberships, ownership, authentication rules and grants, not the spelling.

### Is a PostgreSQL role limited to one database?

No. Roles exist across the whole cluster. Authentication rules, `CONNECT` privileges, memberships and grants decide what a role can reach. When database ownership is not a strong enough boundary, use a separate cluster.

### What role does PGSandbox give my tests?

A non-superuser login role named `sandbox` that owns the `postgres` database in a cluster created for that run. It cannot create databases or roles. You can confirm this with the `pg_roles` query above.

## Related pages

- [Set up the open-source runner](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md)
- [Templates](/docs/templates/)
- [Expiry and cleanup](/docs/expiry/)
- [Create a Postgres user limited to one database](/blog/per-sandbox-postgres-roles-coding-agents)
- [Postgres MCP server safety checklist](/blog/postgres-mcp-server-safety-checklist/)
- [What is a database sandbox?](/blog/what-is-database-sandbox/)
