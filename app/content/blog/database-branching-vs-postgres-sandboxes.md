+++
title = "Database Branching in Postgres: What Merges and What Does Not"
slug = "database-branching-vs-postgres-sandboxes"
description = "What a database branch copies, what Neon, Supabase, PlanetScale, Xata and Aurora each do, a free script for a database per Git branch, and the conflicts Git misses."
author = "PGSandbox Team"
date = "2026-06-29"
draft = false
+++
Database branching gives each piece of work its own writable copy of a database. You can run a migration, delete rows or break a table there, and the original does not change.

The name comes from Git, but one part of Git is missing: the data never merges back. You merge the migration files, then run them on the main database. Two migrations can each pass on their own branch and still fail together, and Git will not always warn you.

*Published June 29, 2026. Rewritten December 29, 2026. Tested on PostgreSQL 17.12, 18.0 and 19.0.*

## What is in a new branch?

It depends on the provider. This is the first thing to check, because "branch" can mean a full copy of production or an empty server.

| Provider | A new branch starts with | How changes reach production |
| --- | --- | --- |
| [Neon](https://neon.com/docs/introduction/branching) | The parent's schema and data. Schema only is an option | You run your migrations there. There is [no automatic merge](https://neon.com/branching/advanced-branching-workflows) |
| [Xata](https://xata.io/docs/core-concepts/branching) | The parent's schema and data | You run your migrations there |
| [Aurora PostgreSQL](https://aws.amazon.com/about-aws/whats-new/2026/12/aurora-postgresql-branching-preview/) (preview) | The parent's schema and data | You run your migrations there, for example [with Liquibase or Flyway](https://docs.aws.amazon.com/AmazonRDS/latest/AuroraUserGuide/aurora-branching-how-it-works.html) |
| [Supabase](https://supabase.com/docs/guides/deployment/branching) | Settings, plus a schema built from your migrations. No data unless you add it | Merging the branch runs the new migrations |
| [PlanetScale Postgres](https://planetscale.com/docs/postgres/branching) | Nothing, or a restored backup | You apply the same changes by hand |

We read these pages on December 29, 2026. We did not test the services.

Neon, Xata and Aurora use copy-on-write storage. The branch shares the parent's data and stores only what changes, so a large database can be branched quickly.

Quick access to production data is also the main risk. A full branch usually holds real customer rows, and any laptop, preview app or coding agent that connects to it may be able to read them. Start with the schema and [made-up rows](/blog/generate-test-data-postgres) unless the test needs more.

## What happens when two branches merge?

We made two copies of a small `orders` database and ran one migration on each. All ten migrations below passed alone. Then we ran each pair on a fresh copy, in both orders.

| Branch A | Branch B | Both together |
| --- | --- | --- |
| Adds `status` as text | Adds `status` as a number | The second one fails |
| The same, with `IF NOT EXISTS` | The same, with `IF NOT EXISTS` | **Both pass.** The column type depends on which ran first |
| Renames `total` to `amount` | Adds a PL/pgSQL function that reads `total` | **Both pass.** The function fails when called |
| Renames `total` to `amount` | Adds a view that reads `total` | Fails if the rename runs first, works if the view does |
| Adds a check that `total` is above zero | Inserts a refund of -5 | The second one fails |

If the migrations are in separate files, Git sees no conflict in any of these.

The two bold rows are the dangerous ones. Every migration reports success, and the problem appears later. PostgreSQL does not check the table and column names inside a PL/pgSQL function until it runs, so the function was created without complaint:

```text
ERROR:  column "total" does not exist
```

Three habits help:

1. **Test again after main changes.** Make a new copy of the current main schema, then run your migration on it. A branch made last week only proves the migration worked last week.
2. **Run the application's tests after the migration.** They find a broken function only if they call it, so test the ones that read the changed table.
3. **Leave `IF NOT EXISTS` out of ordinary migrations.** It turns a clear error into a column of the wrong type.

Do not copy rows back from a branch either. The next `orders` id was the same number in the original and in its copy, so new rows in each would share ids.

## Can plain PostgreSQL do branching?

Partly. PostgreSQL has no branch command, but `CREATE DATABASE` can copy another database on the same server:

```sql
CREATE DATABASE shop_feature TEMPLATE shop_main;
```

There are two limits. Nobody may be connected to `shop_main` during the copy, so this suits a prepared development database, not a live one. And by default it is a full copy, so it takes time and disk space in proportion to the size.

PostgreSQL 18 added a setting that can remove the second limit:

```sql
SET file_copy_method = clone;
CREATE DATABASE shop_feature TEMPLATE shop_main STRATEGY file_copy;
```

With `clone`, PostgreSQL [asks the operating system](https://www.postgresql.org/docs/18/runtime-config-resource.html) to copy the files, which lets some file systems share the blocks instead of duplicating them. The setting is only offered where the operating system supports it.

On our file system the command worked but still copied everything. These are median times for a 753 MB database on PostgreSQL 18.0, five copies each, on a busy shared machine with `fsync` off:

| Method | Median |
| --- | --- |
| Default (`wal_log`) | 1,584 ms |
| `file_copy` | 596 ms |
| `file_copy` with `clone` | 566 ms |

So `clone` gained us almost nothing. To see whether your disk can share blocks on Linux, run `cp --reflink=always` on a file in the data directory's file system. If it answers `Operation not supported`, expect a full copy. `file_copy` also forces a checkpoint before and after, which can slow a busy server.

## A database for each Git branch

This script keeps one local database per Git branch, copied from `shop_main`. Save it as `db-branch` and make it executable:

```bash
#!/usr/bin/env bash
# One local database per Git branch, copied from a template.
# Usage: db-branch [use|reset|stale]
set -euo pipefail
base=${DB_TEMPLATE:-shop_main}
[ "${#base}" -le 22 ] ||
  { echo "DB_TEMPLATE must be 22 characters or fewer" >&2; exit 2; }

name() {
  local slug hash
  slug=$(printf %s "$1" | tr 'A-Z' 'a-z' | tr -cs 'a-z0-9' _ | cut -c1-30)
  hash=$(printf %s "$1" | git hash-object --stdin | cut -c1-8)
  echo "${base}__${slug}_${hash}"
}
databases() {
  psql -XAtq -d postgres -v ON_ERROR_STOP=1 -v prefix="${base}__" \
    <<<"SELECT datname FROM pg_database WHERE starts_with(datname, :'prefix')"
}
current() {
  local branch
  branch=$(git symbolic-ref --quiet --short HEAD) ||
    { echo "Not on a Git branch" >&2; return 1; }
  name "$branch"
}

case ${1:-use} in
  use)    # create the database if it is missing, then print its name
    db=$(current); existing=$(databases)
    grep -qxF "$db" <<<"$existing" || createdb --template "$base" "$db"
    echo "$db" ;;
  reset)  # throw the branch database away and copy the template again
    db=$(current)
    dropdb --if-exists --force "$db"
    createdb --template "$base" "$db"
    echo "$db" ;;
  stale)  # list databases whose Git branch no longer exists here
    existing=$(databases)
    live=$(git for-each-ref --format='%(refname:short)' refs/heads |
      while IFS= read -r branch; do name "$branch"; done)
    grep -vxF "$live" <<<"$existing" || true ;;
  *) echo "Usage: db-branch [use|reset|stale]" >&2; exit 2 ;;
esac
```

Prepare `shop_main` once by loading your schema and seed data. The [template database guide](/blog/postgres-template-database-vs-task-sandbox) shows how to close it to connections so copies never fail. Then, inside your repository:

```bash
PGDATABASE=$(./db-branch) && export PGDATABASE   # create or reuse this branch's database
./db-branch reset                  # start again from shop_main
./db-branch stale                  # databases whose Git branch is gone
```

Run the first line again after you switch branches. `reset` disconnects anyone using the branch's database and deletes everything in it.

`stale` lists every database whose name starts with `shop_main__` and matches no local branch in this clone. That can include one you named yourself, or one that belongs to another clone. Read the list. If every name on it can go, run:

```bash
./db-branch stale | xargs -r -n1 dropdb
```

Three details matter:

- **The name ends in a hash.** PostgreSQL cuts names at 63 bytes. When we created databases for two long branch names that differed only at the end, the second failed with `already exists`. The hash keeps them apart. It must fit too, so the script refuses a template name longer than 22 characters. Use plain ASCII letters.
- **`reset` is the merge check.** After other work lands on main, rebuild `shop_main`, run `reset`, then run your migrations and tests.
- **Use a different `DB_TEMPLATE` name for each repository and each separate clone.** Otherwise one lists the other's databases as stale.

These copies still share one server, including its logins and settings. A process that can connect as an administrator can reach all of them.

## Which kind of branch do you need?

| You need | Use |
| --- | --- |
| A quick copy of production-sized data | A copy-on-write provider, such as Neon, Xata or Aurora |
| A preview app with its own login and storage | Supabase branches, or your host's preview setup |
| A database per Git branch on your laptop | The script above |
| A separate server for each test run, pull request or coding agent | A container, or a disposable sandbox |

A sandbox differs from a branch in one way that matters: it is not tied to a parent database. It starts from a prepared copy, runs one job and is deleted. That suits tests and coding agents. It does not suit a preview app that must stay up for a week.

[PGSandbox](/), which publishes this guide, makes that last kind. You prepare a template from your migrations and made-up rows, and each run gets its own PostgreSQL server that is deleted within three hours. Its [GitHub Action](/docs/github-actions) gives each pull request a database copied from the main branch's template, runs the new migrations there and comments with what changed. The hosted service is in beta and [by invitation](/waitlist). The [command-line runner](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md) is free and open source, and works on Linux.

It is not a way to branch production. It does not host your main database or copy live data. If you need those, choose one of the providers above.

## FAQ

### Is a database branch the same as a backup?

No. Do not rely on a branch as your only copy. Neon can also [restore to an earlier point](https://neon.com/docs/introduction/branching), but only as far back as the history you keep.

### Do I need a branch for every pull request?

Only for pull requests that change the schema or depend on specific data. For the rest, [resetting one test database](/blog/reset-postgres-database-between-tests) is quicker. If you do create one each time, delete it when the pull request closes.

### Can I test a migration without branching?

Yes. Any copy with realistic rows will do. Our [migration testing guide](/blog/database-migration-testing-agent-pr) shows eight migrations that pass on empty tables, and what they do when rows exist.

## How we tested

On December 29, 2026 we ran the merge pairs, the SQL and the script on new PostgreSQL 17.12, 18.0 and 19.0 servers on Linux, with the same results on all three. The `file_copy_method` setting exists only from version 18. The script was tried with long names, quotes and capital letters in branch names, deleted branches and a detached checkout. We did not test macOS, or a file system that can share blocks.
