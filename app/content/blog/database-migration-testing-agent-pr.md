+++
title = "Database Migration Testing in Postgres: What Empty DBs Miss"
slug = "database-migration-testing-agent-pr"
description = "We ran eight Postgres migrations on an empty database and on one with old rows. All eight passed empty. Here is how to catch the failures before you merge."
author = "PGSandbox Team"
date = "2026-07-05"
draft = false
+++
To test a Postgres migration, run it against a database that has the previous schema and the kinds of old rows it will meet in production. Then check three things: the command succeeded, the data is correct, and the schema changed only where you meant it to. Do this on a copy you can throw away, and start each attempt from a fresh one.

An empty database is not enough. We ran eight ordinary migrations twice, once on empty tables and once on tables holding six awkward rows. All eight passed on the empty tables. With rows, seven failed and the eighth succeeded but wrote a wrong value.

*Published July 5, 2026. Updated December 23, 2026. Tested on PostgreSQL 17.12.*

This guide covers schema and data changes inside one Postgres database. Moving data from one system to another is a different job, also called migration testing.

## Eight migrations that pass on an empty database

| Migration | Old row that breaks it | Result with rows |
| --- | --- | --- |
| `SET NOT NULL` on `email` | A customer with no email | `23502` |
| Unique index on `lower(email)` | Same address, different case | `23505` |
| Foreign key to `customers` | An order for a deleted customer | `23503` |
| `CHECK` on `status` | An old spelling, `PAID` | `23514` |
| `text` to `integer` | An empty string | `22P02` |
| New `NOT NULL` column, no default | Any row at all | `23502` |
| Unique index, `CONCURRENTLY` | Same address, different case | `23505`, and an invalid index stays behind |
| Backfill with `total - discount` | A discount that is `NULL` | **Succeeds**, but the total is `NULL` |

The last row is the dangerous one. The command exits 0, the schema looks right, and one order has lost its total. Only a check on the data finds it.

CI usually builds its database by replaying every migration from nothing. That proves a new install works. It says nothing about the database you already have. Nor does it tell you what happens when [two branches change the same table](/blog/database-branching-vs-postgres-sandboxes).

## 1. Build a template of the old schema, with awkward rows

Start from the schema as it is *before* your migration. Use your existing migration files up to that point, or a schema dump from a source you are allowed to copy. The [clone guide](/blog/how-to-clone-postgres-database-sandbox) covers the dump.

Here is the schema we used, as `before.sql`:

```sql
CREATE TABLE customers (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    email text,
    age text
);
CREATE TABLE orders (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    customer_id bigint,
    status text NOT NULL DEFAULT 'new',
    total_cents integer NOT NULL,
    discount_cents integer
);
```

Then write the rows that could break it, as `awkward.sql`:

```sql
INSERT INTO customers (email, age) VALUES
    ('a@example.com', '34'),
    ('A@example.com', ''),       -- same address, different case; empty age
    (NULL, NULL);                -- no email
INSERT INTO orders (customer_id, status, total_cents, discount_cents) VALUES
    (1, 'paid', 1000, NULL),     -- no discount recorded
    (2, 'PAID', 1000, 250),      -- old spelling of a status
    (99, 'new', 500, 0);         -- customer 99 was deleted
```

Use invented values. To learn which cases exist, run read-only counts on production, such as how many emails are null, and copy the shape instead of the rows.

Build both files into a template with the open-source [PGSandbox runner](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md):

```bash
export PGBIN=/usr/lib/postgresql/17/bin
./pgsandbox build shop-before-042 before.sql awkward.sql
```

Use the same PostgreSQL major version as production. Each copy made from this template is a separate Postgres server, so a failed attempt cannot affect the next one.

## 2. Run the real migration command on a fresh copy

Save this as `check-migration.sh` next to the runner. It creates a copy, runs your command, checks the data, prints the schema change and deletes the copy.

```bash
#!/usr/bin/env bash
# usage: ./check-migration.sh TEMPLATE COMMAND [ARGS...]
set -euo pipefail
export PATH="$PGBIN:$PATH"
template=$1; shift
run=$(./pgsandbox create "$template" --ttl 900)
id=$(jq -r .id <<<"$run")
trap './pgsandbox delete "$id"' EXIT
export DATABASE_URL=$(jq -r .url <<<"$run")   # never log it

dump() { pg_dump "$DATABASE_URL" --schema-only --restrict-key=x; }
dump > schema-before.sql
"$@"
dump > schema-after.sql
psql "$DATABASE_URL" -X -v ON_ERROR_STOP=1 -f assert.sql
diff -u schema-before.sql schema-after.sql || [ $? -eq 1 ]
```

Pass the command your deploys use:

```bash
./check-migration.sh shop-before-042 npm run db:migrate
```

If it is Rails, Django, Flyway or Drizzle, call that tool. Pasting the SQL into `psql` skips the parts that often go wrong, such as whether the tool wraps the file in a transaction.

If your migrations are plain SQL, keep `ON_ERROR_STOP`. Without it, `psql` carries on after an error in a file and still exits 0.

## 3. Check the data, not only the exit code

`assert.sql` holds the facts that must be true afterwards. This one covers the backfill:

```sql
DO $$
BEGIN
    IF (SELECT count(*) FROM orders) <> 3 THEN
        RAISE EXCEPTION 'orders were lost or added';
    END IF;
    IF EXISTS (
        SELECT 1 FROM orders
        WHERE payable_cents IS DISTINCT FROM
            CASE id WHEN 1 THEN 1000 WHEN 2 THEN 750 WHEN 3 THEN 500 END
    ) THEN
        RAISE EXCEPTION 'payable_cents is wrong for at least one order';
    END IF;
END
$$;
```

Write out the expected values by hand. If the check repeats the migration's own formula, it repeats the migration's bug.

`IS DISTINCT FROM` matters here. With `<>`, a `NULL` total compares as unknown and the check passes.

Now run it against the broken backfill, saved as `042.sql`:

```sql
ALTER TABLE orders ADD COLUMN payable_cents integer;
UPDATE orders SET payable_cents = total_cents - discount_cents;
```

```bash
./check-migration.sh shop-before-042 \
  sh -c 'psql "$DATABASE_URL" -X -v ON_ERROR_STOP=1 -f 042.sql'
```

It stops with `payable_cents is wrong for at least one order` and exit code 3. Change the formula to `total_cents - COALESCE(discount_cents, 0)` and it passes. See the check fail once before you trust it.

## 4. Read the schema diff

The script prints a diff of the schema before and after. For the backfill it shows one added column. Anything you did not expect is worth a question before review: a dropped column where you meant a rename, or an index that went missing.

`--restrict-key=x` keeps the diff clean. Current `pg_dump` releases write a random key into every plain dump, so two dumps of the same database differ without it. If your `pg_dump` rejects the option, it is an older minor release; update it, or leave the option out.

An empty diff does not mean nothing happened. Changed rows never appear in a schema diff.

## 5. See which locks it takes

A migration can be correct and still stop your application. To list its locks, run it in a transaction, look, and roll back:

```sql
BEGIN;
ALTER TABLE customers ALTER COLUMN email SET NOT NULL;
SELECT relation::regclass, mode
FROM pg_locks
WHERE pid = pg_backend_pid() AND relation = 'customers'::regclass;
ROLLBACK;
```

These were the strongest locks we saw:

| Migration | Lock | Blocks |
| --- | --- | --- |
| `SET NOT NULL`, `CHECK`, type change | `ACCESS EXCLUSIVE` | Reads and writes |
| Foreign key | `SHARE ROW EXCLUSIVE`, both tables | Writes |
| `CREATE INDEX` | `SHARE` | Writes |

A small copy tells you which lock, not how long it is held. That depends on table size and on what else is running. Two habits limit the damage:

- **Set a lock timeout.** We left a transaction open that had only read the table, then ran `SET NOT NULL` with `lock_timeout=2s`. It gave up with `55P03`. Without the timeout it would have kept waiting, with later queries queued behind it.
- **Split the slow part.** Add a foreign key or `CHECK` as `NOT VALID`, then run `VALIDATE CONSTRAINT` separately. The [ALTER TABLE documentation](https://www.postgresql.org/docs/current/sql-altertable.html) explains which steps scan the table.

### Concurrent indexes need two extra checks

`CREATE INDEX CONCURRENTLY` lets writes continue, but it fails inside a transaction with `25001`. Many migration tools open one for you, so check how yours turns it off.

When a concurrent build fails, it leaves the index behind, marked invalid. In our run the duplicate email did exactly that. Look for leftovers before you retry:

```sql
SELECT indexrelid::regclass FROM pg_index WHERE NOT indisvalid;
```

Drop what it finds and build again. The [CREATE INDEX documentation](https://www.postgresql.org/docs/current/sql-createindex.html#SQL-CREATEINDEX-CONCURRENTLY) describes the cleanup.

## Prisma: give the shadow database its own copy

`prisma migrate deploy` applies committed migrations and needs one database. `prisma migrate dev` also needs a shadow database, which it creates by itself. The runner's `sandbox` role cannot create databases, so that step fails with `P3014`.

Create two copies from a blank template and pass the second as the shadow. This is for Prisma 6:

```prisma
datasource db {
  provider          = "postgresql"
  url               = env("DATABASE_URL")
  shadowDatabaseUrl = env("SHADOW_DATABASE_URL")
}
```

Prisma also rejects the runner's URL as printed, with `P1013: empty host in database URL`, because the host is a socket folder given as a parameter. Add a placeholder host:

```bash
export DATABASE_URL="${DATABASE_URL/@\//@localhost/}"
export SHADOW_DATABASE_URL="${SHADOW_DATABASE_URL/@\//@localhost/}"
```

With both changes, `migrate deploy` and `migrate dev` worked on Prisma 6.19.3. Prisma erases the shadow database, so never point it at one you need. Prisma 7 moves this setting to `prisma.config.ts`, which we did not test. The [Prisma 6 documentation](https://www.prisma.io/docs/orm/v6/prisma-migrate/understanding-prisma-migrate/shadow-database) has the details.

## When a coding agent writes the migration

Give the agent the template name and the script, and only the URL of its own copy. It can fail as often as it needs to without touching a shared database.

Ask for this in the pull request:

```text
Migration check
- Template: shop-before-042 (PostgreSQL 17), old rows included
- Command: npm run db:migrate
- Data checks: 3 orders kept, payable_cents correct including a NULL discount
- Seen to fail: yes, without COALESCE
- Schema diff: one column added to orders
- Strongest lock: ACCESS EXCLUSIVE on orders
- If it goes wrong: drop the column; nothing reads it yet
```

"Seen to fail" is the line to look for. A check that has never failed may not be checking anything. Leave out connection strings and full table output.

## What this does not prove

- **Timing.** Six rows say nothing about how long a scan or rewrite takes on millions. Rehearse on a copy of similar size.
- **Old code against the new schema.** During a deploy, the previous version of your app still runs. Test it against the migrated copy too.
- **Rows you did not think of.** The test is only as good as the rows in it. Add one each time production surprises you.

## Checks for specific features

- [Foreign key cascades](/blog/test-postgres-foreign-key-cascades)
- [Triggers](/blog/test-postgresql-triggers)
- [Row-level security](/blog/test-postgres-row-level-security)
- [Generated columns](/blog/test-postgresql-generated-columns)
- [Partial indexes](/blog/test-postgresql-partial-indexes)
- [Extensions](/blog/test-postgres-extensions-locally)
- [Materialized views](/blog/test-postgresql-materialized-views)

## What we tested

On December 23, 2026, we used PostgreSQL 17.12 and the runner at commit 76a9353. Each of the eight migrations ran on its own fresh copy, once empty and once with the six rows above. We also ran the script, both versions of the backfill, the lock queries, the lock timeout and the Prisma steps. We did not run the hosted service, other PostgreSQL versions or other migration tools for this guide.

## FAQ

### Should migration tests run in CI or before the pull request?

Both. Run it locally while you are still changing the migration, then run the same script in CI. Keep the job that replays every migration from nothing as well, because it catches different mistakes.

### Do I need to test the rollback?

Only if you plan to use one. If your team only moves forward, write down what you would do instead. Dropping a new, unused column is easy. Undoing a type change that lost data is not.

### Can I use Testcontainers for this?

Yes. What matters is the starting point: the old schema with awkward rows, not an empty database. If you can't run Docker, see the [Testcontainers alternatives for Postgres](/blog/testcontainers-vs-disposable-postgres-sandboxes).

### Can I use a copy of production?

Only if you are allowed to and private data is removed first. A few invented rows are a good start, because you choose the hard cases yourself.
