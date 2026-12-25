+++
title = "Postgres Schema Snapshots for Agent Migration Reviews: pg_dump Before and After"
slug = "postgres-schema-snapshots-agent-migration-reviews"
description = "Review an agent's Postgres migration with a schema snapshot: copy a database built from main, run pg_dump --schema-only before and after the migration, and diff the two. Includes what a schema-only dump does and doesn't catch."
author = "PGSandbox Team"
date = "2026-07-06"
draft = false
+++
To review a Postgres migration from a coding agent, take two schema snapshots: run `pg_dump --schema-only` on a throwaway database built from `main`, apply the pull request's migration, dump again, and diff the two files. The diff shows the tables, columns, indexes, constraints, functions and policies the migration actually changed. It shows nothing about data, so pair it with a few targeted checks.

You can do this with any disposable Postgres. This guide uses the open-source [PGSandbox runner](https://github.com/LVTD-LLC/pgsandbox) because it gives each run a private copy of a prebuilt template, so the "before" state is always exactly `main`.

## What a schema snapshot is

A schema snapshot is a text record of a database's structure at one moment. For migration review you want two of them, before and after, taken from the same starting point.

`pg_dump` already produces one. With `--schema-only` it will "dump only the object definitions (schema), not data" ([pg_dump docs](https://www.postgresql.org/docs/17/app-pgdump.html)). The output is ordinary SQL, so `diff -u` works on it and reviewers can read the result.

Two flags make the output easier to compare:

- `--no-owner` drops the `ALTER ... OWNER` statements. Ownership is the same in every copy, so these lines are noise.
- `--no-privileges` drops `GRANT` and `REVOKE` commands ([pg_dump docs](https://www.postgresql.org/docs/17/app-pgdump.html)). Keep this flag only if the migration should not touch privileges. More on that below.

If you prefer, you can query the [system catalogs](https://www.postgresql.org/docs/17/catalogs.html) instead and diff those results. For most reviews `pg_dump` is simpler, and every PostgreSQL install already includes it.

## The workflow

1. Build a template from the migrations (and synthetic seed data) on `main`.
2. Create a copy of that template for this run.
3. Dump the schema.
4. Run only the migrations the branch adds.
5. Dump again and diff.
6. Delete the copy.

Building from `main`, and not from whatever is in a shared development database, is the important part. The "before" dump then describes the state the migration will meet after merge, not a database someone changed by hand last week.

## A tested script

This script runs the whole loop with the PGSandbox runner. It assumes plain SQL migrations in `migrations/`, a synthetic `seed.sql`, and `./pgsandbox` in the repository root. The runner needs Linux, Python 3, GNU coreutils and the PostgreSQL server tools; `PGBIN` points at them.

```bash
#!/usr/bin/env bash
# Compare the schema before and after this branch's new migrations.
set -euo pipefail
export PGBIN="${PGBIN:-/usr/lib/postgresql/17/bin}"

dump() {
  "$PGBIN/pg_dump" --schema-only --no-owner --no-privileges \
    --restrict-key=schemadiff "$DATABASE_URL" > "$1"
}

base=$(git merge-base origin/main HEAD)
template="main-$(git rev-parse --short=12 "$base")"
work=$(mktemp -d)
git archive "$base" migrations seed.sql | tar -x -C "$work"

# 1. Template from main's migrations, once per main commit
if ! out=$(./pgsandbox build "$template" "$work"/migrations/*.sql "$work"/seed.sql 2>&1); then
  grep -q 'Template exists' <<<"$out" || { echo "$out" >&2; exit 1; }
fi

# 2. A private copy of that template for this run
run=$(./pgsandbox create "$template" --ttl 1800)
id=$(jq -r .id <<<"$run")
trap './pgsandbox delete "$id"; rm -rf "$work"' EXIT
export DATABASE_URL=$(jq -r .url <<<"$run")   # never log it

# 3. Dump, migrate, dump, diff
dump schema-before.sql
git diff --name-only --diff-filter=A "$base" HEAD -- migrations/ | sort |
  while read -r f; do
    psql "$DATABASE_URL" -X -q -v ON_ERROR_STOP=1 -f "$f"
  done
dump schema-after.sql

if diff -u schema-before.sql schema-after.sql > schema.diff; then
  echo "No schema changes"
else
  cat schema.diff
fi
```

Some notes on how it behaves:

- **Template.** `./pgsandbox build` runs each SQL file in order in its own `psql` session with `ON_ERROR_STOP`, as the `sandbox` role. A template name can't be rebuilt, so the name includes the `main` commit. The `if` block reuses an existing template and fails on any other build error. Each new commit on `main` gets a new template.
- **Copy.** `./pgsandbox create` copies the stopped template cluster and starts a private PostgreSQL for it, reachable only through a Unix socket. It prints JSON with `id`, `url` and `expires`. You connect as `sandbox`, a non-superuser that owns the `postgres` database.
- **Cleanup.** The `trap` deletes the copy when the script exits, including when a migration fails. `--ttl 1800` is a backstop: a timer deletes the run after 30 minutes even if the script is killed. The default TTL is three hours and the maximum is 10800 seconds. On long-lived machines, also run `./pgsandbox reap` from cron so expired runs are removed after a reboot. See the [runner guide](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md).
- **Restrict key.** Since PostgreSQL 17.6, `pg_dump` writes `\restrict` and `\unrestrict` lines with a random key into plain-text dumps, as part of the fix for CVE-2025-8714 ([17.6 release notes](https://www.postgresql.org/docs/17/release-17-6.html)). Two dumps of the same unchanged database then differ on those lines. `--restrict-key` sets a fixed key ([pg_dump docs](https://www.postgresql.org/docs/17/app-pgdump.html)). If your `pg_dump` doesn't accept the flag, filter those lines out before diffing.
- **Versions.** Use a `pg_dump` at least as new as the server. `pg_dump` "cannot dump from PostgreSQL servers newer than its own major version" ([pg_dump docs](https://www.postgresql.org/docs/17/app-pgdump.html)). Taking it from `$PGBIN` keeps the two in step.

If your migration tool keeps its own history table (Rails, Django, Prisma, Flyway and others do), a template built from raw SQL won't have those rows, and the tool will try to apply everything again. In that case build the template from SQL that includes the history table, or run the tool's own migrate command against the copy for both steps. Keep the same principle: the "before" state comes from `main`.

The runner is built for a single trusted Linux account and trusted inputs. It's a good fit for your own CI or a trusted agent's machine, not for running untrusted code. Use synthetic seed data only, never production rows or secrets. It accepts four extensions: `pgcrypto`, `citext`, `hstore` and `uuid-ossp`. The [runner guide](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md) covers setup.

## What the diff looked like

We ran the script with PostgreSQL 17.12 through the runner on a small test repository. `main` had a `users` table, an `orders` table, a SQL function `normalize_email`, and three seed users, two of which differ only by case. The branch added one migration:

```sql
alter table users add column deleted_at timestamptz;
create index users_deleted_at_idx on users (deleted_at);
create or replace function normalize_email(e text) returns text
  language sql immutable return lower(trim(e));
alter table orders enable row level security;
create policy orders_owner on orders using (user_id = 1);
update orders set status = 'paid' where id = 1;
```

The diff, trimmed to the changed lines:

```diff
 CREATE FUNCTION public.normalize_email(e text) RETURNS text
     LANGUAGE sql IMMUTABLE
-    RETURN lower(e);
+    RETURN lower(TRIM(BOTH FROM e));
@@
 CREATE TABLE public.users (
     id bigint NOT NULL,
-    email text NOT NULL
+    email text NOT NULL,
+    deleted_at timestamp with time zone
 );
@@
+CREATE INDEX users_deleted_at_idx ON public.users USING btree (deleted_at);
@@
+ALTER TABLE public.orders ENABLE ROW LEVEL SECURITY;
+CREATE POLICY orders_owner ON public.orders USING ((user_id = 1));
```

Every structural change appeared, including the function body and the row-level security policy. The `UPDATE` did not, as expected for a schema-only dump. A second run against the existing template gave an identical diff. Two dumps of an unchanged copy diffed clean once `--restrict-key` was set.

## What a schema-only dump catches

The dump covers object definitions in one database: tables and columns, defaults, constraints, indexes, views and materialized view definitions, sequences, functions and procedures, triggers, row-level security policies, types, and extensions. Because it's SQL text, a changed function body or policy expression shows up as a changed line.

That makes it a good check for two questions a reviewer always has: did the migration do what the pull request says, and did it do anything else?

## What it doesn't catch

A schema-only dump is a structural record. These things are outside it, mostly by design.

| Not in the diff | Why | What to check instead |
| --- | --- | --- |
| Row changes, backfills, deleted rows | `--schema-only` excludes data ([docs](https://www.postgresql.org/docs/17/app-pgdump.html)) | Count queries on the rows the migration touches |
| Sequence and identity positions | Sequence values are data; `--data-only` is the mode that dumps them ([docs](https://www.postgresql.org/docs/17/app-pgdump.html)) | Query `last_value` if the migration resets a sequence |
| Grants and revokes | Hidden by `--no-privileges` | Dump once without the flag when privileges change |
| Roles, tablespaces, cluster settings | `pg_dump` "only dumps a single database"; roles and tablespaces are global objects for `pg_dumpall` ([docs](https://www.postgresql.org/docs/17/app-pgdump.html)) | Review those statements by hand |
| Planner statistics | The dump "does not contain the statistics used by the optimizer" ([docs](https://www.postgresql.org/docs/17/app-pgdump.html)) | `EXPLAIN` on the affected queries |
| Behaviour | Text shows what changed, not whether it works: function results, trigger effects, what a policy lets a role see | Call the function, fire the trigger, query as the application role |
| Locks, rewrites, duration | The dump is taken after the migration has finished | Migration lint and rollout review |

In our test, `--no-privileges` hid a `GRANT SELECT ON users TO PUBLIC` completely: the dumps with and without the grant were identical. Without the flag, the `GRANT` line appeared.

For behaviour, the guides on [testing triggers](/blog/test-postgresql-triggers/), [row-level security](/blog/test-postgres-row-level-security/) and [materialized views](/blog/test-postgresql-materialized-views/) go further than a diff can.

## Invalid indexes and why seed data matters

One case deserves its own section. PostgreSQL documents that a failed `CREATE INDEX CONCURRENTLY` can leave behind an index marked invalid, which is "ignored for querying purposes because it might be incomplete" but still adds update overhead ([CREATE INDEX docs](https://www.postgresql.org/docs/17/sql-createindex.html#SQL-CREATEINDEX-CONCURRENTLY)).

We added a second migration to the test branch:

```sql
create unique index concurrently users_email_lower_key on users (lower(email));
```

Against the seed data it failed, as it should:

```text
ERROR:  could not create unique index "users_email_lower_key"
DETAIL:  Key (lower(email))=(a@example.test) is duplicated.
```

The script exited non-zero and the `trap` deleted the copy. When we ran the same migration by hand and then dumped the schema, the diff was empty, even though the catalog still held the index with `indisvalid = false`. In our PostgreSQL 17.12 test, `pg_dump` left the invalid index out of the dump. So check the catalog directly after any concurrent index build:

```sql
select indexrelid::regclass as invalid_index
from pg_index
where not indisvalid;
```

`indisvalid` is documented in [`pg_index`](https://www.postgresql.org/docs/17/catalog-pg-index.html). An empty result is what you want.

The failure also shows why the template needs seed data. With an empty `users` table the unique index would have built cleanly, and the review would have missed the duplicate problem. A few synthetic rows covering the edge cases (mixed-case emails, `NULL`s, orphaned children) make the migration meet the data that will break it.

## Putting it in the pull request

Attach `schema.diff`, or paste it if it's short, along with:

- The `main` commit the template was built from.
- The migration files applied.
- The results of any targeted checks (invalid indexes, duplicate counts, `NULL` counts), as counts, not rows.
- Confirmation that the run was deleted.

An unexpected object in the diff means the migration isn't ready for review. An empty diff on a migration that was supposed to change structure means something didn't run.

Keep the connection URL out of the pull request and out of logs. It contains the run's password.

## Hosted option

If you don't want to run Linux machines for this, the [hosted API](/docs/api) (currently in beta) does the same create-copy-delete cycle. The `./pg-cloud` wrapper in the runner repository creates a database, sets `DATABASE_URL` and the libpq variables for a child command, and asks for deletion even if the command fails:

```bash
./pg-cloud --template orders-v1 --ttl 900 -- ./dump-migrate-dump.sh
```

Here `dump-migrate-dump.sh` stands for steps 3 to 5 of the script above. Hosted templates are uploaded as plain SQL through `POST /api/v1/templates`. The beta allows three live databases and five stored templates per account, with 320 MiB of temporary storage per cluster. Running databases can be lost during maintenance, and the data should be synthetic. Your local `pg_dump` must be at least the server's major version (13 to 18). We haven't tested this path for this post. See [getting started](/docs/getting-started).

The PGSandbox [MCP server](/docs/mcp) lets an agent start a database, run SQL and describe the schema with `get_schema`. That tool returns a JSON document rather than a `pg_dump` file, so an agent can compare it before and after a migration, but the output will not match the script above. To run this exact workflow, run the script for the agent, or give a trusted agent a short-lived URL from `./pgsandbox create`.

## Where this fits

A schema diff isn't a migration test, a linter, or a rollout plan. The [migration testing workflow](/blog/database-migration-testing-agent-pr/) covers running the migration against representative data. Lint tools such as `atlas migrate lint` look for destructive changes, locks and table rewrites before anything runs ([Atlas docs](https://atlasgo.io/versioned/lint)). The schema diff sits between them as review evidence: a short, readable record of what the migration did to the structure of a copy of `main`.

## FAQ

### Is a schema snapshot a backup?

No. A schema-only dump has no data. Use proper backup tooling for recovery.

### Should I diff catalog queries instead of pg_dump output?

Use catalog queries for things the dump leaves out or that need exact values, such as invalid indexes. For the overall before-and-after picture, `pg_dump` is shorter to set up and easier to read.

### What does an empty diff mean?

The migration changed no object definitions that `pg_dump` writes. That's expected for a data-only migration. For any other migration, check that the files ran against the copy, and look at grants, global objects and invalid indexes, which the diff can't show.

### Does this work with Django, Rails or Prisma?

Yes, as long as the "before" database reflects `main`, including the migration tool's history table. Then run the tool's migrate command between the two dumps.
