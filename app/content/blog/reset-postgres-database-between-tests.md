+++
title = "Reset a Postgres Database Between Tests: 4 Ways, Timed"
slug = "reset-postgres-database-between-tests"
description = "Rollback, DELETE, TRUNCATE or a template copy? We timed four ways to reset a Postgres test database and checked what each one leaves behind."
author = "PGSandbox Team"
date = "2026-12-22"
draft = false
+++
To reset a Postgres database between tests, wrap each test in a transaction and roll it back. When the code under test commits or uses its own connection, delete the rows instead, or truncate every table in one statement. When tests change the schema or seed data, drop the database and copy it again from a template.

Rollback took about 0.1 ms in our tests, whatever the schema size. The choice between the other three is less obvious. `TRUNCATE` got slower as we added tables, even empty ones. `DELETE` was faster for small tests and then took 3.6 seconds in one case where `TRUNCATE` took 0.1.

*Published December 22, 2026. Tested on PostgreSQL 17.12.*

## Which reset should you use?

| Your tests | Use | Watch for |
| --- | --- | --- |
| Run on one connection and never commit | Transaction rollback | Commit-time behavior is never tested |
| Commit a few rows | `DELETE`, children first | Slow on large tables that others reference |
| Commit many rows | One `TRUNCATE` naming every table | Cost grows with table count |
| Change seed rows, tables or views | Template database copy | Needs `CREATEDB` and no open connections |
| Change roles or server settings | A new cluster | Slowest; use one per run, not per test |

A practical setup uses two: rollback for most tests, and one of the others for the tests that must commit. Django ships that split. Its [`TestCase` rolls back and `TransactionTestCase` truncates](https://docs.djangoproject.com/en/stable/topics/testing/tools/#transactiontestcase).

## How long each reset takes

Each test inserted 16 rows across four tables, then we timed only the reset. Every table had a primary key and one to three more indexes, and all but the first had two foreign keys. Times are medians of 21 runs, in milliseconds, with `fsync=off`.

| Reset | 10 tables | 200 tables |
| --- | --- | --- |
| `ROLLBACK` | 0.09 | 0.09 |
| `DELETE` from every table | 7 | 151 |
| `TRUNCATE` every table | 21 | 440 |
| Template copy, `WAL_LOG` | 53 | 269 |
| Template copy, `FILE_COPY` | 64 | 230 |

The template rows include disconnecting, `DROP DATABASE`, `CREATE DATABASE` and reconnecting. At 200 tables, copying the whole database was quicker than truncating it.

Then we added 100,000 rows to one table before each reset, this time in a 50-table schema. The large case is a median of seven runs:

| Reset | 16 rows | 100,016 rows |
| --- | --- | --- |
| `ROLLBACK` | 0.08 | 0.17 |
| `DELETE` from every table | 33 | 3,613 |
| `TRUNCATE` every table | 109 | 105 |
| Template copy, `WAL_LOG` | 82 | 120 |
| Template copy, `FILE_COPY` | 77 | 86 |

So `TRUNCATE` cost follows the number of tables, `DELETE` cost follows the number of rows, and a template copy follows the size of the template.

### Why DELETE fell off a cliff

Two other tables had foreign keys pointing at the big one. `EXPLAIN ANALYZE` showed where the time went:

```text
Delete on t004 (actual time=124.761..124.762 rows=0 loops=1)
Trigger for constraint t008_parent_id_fkey: time=1823.729 calls=100000
Trigger for constraint t009_parent_id_fkey: time=1838.884 calls=100000
Execution Time: 3803.603 ms
```

Removing the rows took 125 ms. The other 3.7 seconds went on checking, row by row, that nothing in the two child tables still pointed at them. Both child tables were empty and indexed.

### How far to trust these numbers

We ran this on a shared 12-core Linux machine that was busy with other work, so trust the shape more than the digits. Some template copies took several seconds when the disk was busy. The slowest took 7.6.

Disk flushing matters even more. With `fsync=on`, the 50-table medians over seven runs were 85 ms for `DELETE`, 224 ms for `TRUNCATE` and 2,537 ms for a `WAL_LOG` template copy. This machine flushes slowly, at about 45 ms per `fsync`, so a laptop SSD should do better. PostgreSQL lists `fsync=off` among its [settings for non-durable use](https://www.postgresql.org/docs/current/non-durability.html). Use it only on a server whose data you can lose.

## What each reset leaves behind

Speed is half the question. We made one test insert rows, change a seed price, create a table, create a role and change a database setting. A second connection, standing in for the app's own pool, committed one more row. Then we reset and looked at what was left.

| Reset | Undone | Left behind |
| --- | --- | --- |
| Rollback | The test's own rows, seed change, table, role and setting | The second connection's row; advanced IDs |
| `DELETE` | Rows in the tables you name | Seed change, new table, role, setting; advanced IDs |
| `TRUNCATE` with `RESTART IDENTITY` | Rows in the tables you name; ID counters | Seed change, new table, role, setting |
| Template copy | Everything inside the database | The role |

Here the seed table was one we chose to keep, so neither `DELETE` nor `TRUNCATE` touched it. `TRUNCATE` without `RESTART IDENTITY` leaves the ID counters where they were.

Two of these are easy to miss.

**IDs do not roll back.** PostgreSQL never reclaims a value taken from a sequence, [even if the transaction aborts](https://www.postgresql.org/docs/current/functions-sequence.html). A test that expects `id = 1` passes alone and fails in the suite. Assert on the ID you got back from the insert.

**Roles belong to the server, not the database.** Dropping the database leaves them in place, so a second run fails with `role already exists`.

## 1. Roll back a transaction

Open a transaction before the test, hand that connection to the test, and roll back at the end. With pytest and psycopg:

```python
import os
import psycopg
import pytest


@pytest.fixture
def db():
    with psycopg.connect(os.environ["DATABASE_URL"]) as conn:
        with conn.transaction(force_rollback=True):
            yield conn
```

Code that opens its own `conn.transaction()` block inside the test gets a savepoint, so it still works. A direct `conn.commit()` raises an error inside the block.

### What rollback hides

A rolled-back test never reaches commit, so anything that happens at commit never happens:

- **Deferred constraints.** We inserted an order for account 999, which did not exist, with the foreign key set to `DEFERRABLE INITIALLY DEFERRED`. The insert succeeded, the row was visible, and the rollback raised nothing. The same insert followed by `COMMIT` failed with `23503`. Run `SET CONSTRAINTS ALL IMMEDIATE` at the end of the test to [force the check](https://www.postgresql.org/docs/current/sql-set-constraints.html). That raised the error in our test too.
- **Notifications.** `NOTIFY` is [delivered only on commit](https://www.postgresql.org/docs/current/sql-notify.html).
- **After-commit hooks.** Djass, which shares an owner with PGSandbox, [tested this in pytest-django](https://djass.dev/blog/django-pytest): an email sent from `transaction.on_commit()` never arrived under the default database mark.
- **Time.** `now()` returns the [start of the transaction](https://www.postgresql.org/docs/current/functions-datetime.html#FUNCTIONS-DATETIME-CURRENT). Two rows inserted 50 ms apart had the same `created_at`, so a test that sorts by it proves nothing. Use `clock_timestamp()` if you need real time.

## 2. DELETE the rows

Delete from child tables first, then parents:

```sql
DELETE FROM orders;
DELETE FROM accounts;
```

This suits a schema where each test touches little data. Sequences keep counting. `DELETE` also takes lighter locks than `TRUNCATE`, so another connection that has only read the table does not block it.

For .NET, [Respawn](https://github.com/jbogard/Respawn) works out the delete order from your foreign keys. Its README also reports deletes beating truncation. Ruby's [DatabaseCleaner](https://github.com/DatabaseCleaner/database_cleaner#what-strategy-is-fastest) supports both and says the answer depends on your tables, which matches what we saw.

## 3. TRUNCATE every table at once

`TRUNCATE` [skips the row scan](https://www.postgresql.org/docs/current/sql-truncate.html), so 100,000 rows cost no more than 16. Name every table in one statement. PostgreSQL refuses to truncate a table that others reference unless they are in the same command.

This function builds that statement from the catalog, so new tables are picked up automatically:

```sql
CREATE OR REPLACE FUNCTION reset_test_data(keep text[] DEFAULT '{}')
RETURNS void LANGUAGE plpgsql AS $$
DECLARE
  tables text;
BEGIN
  IF current_setting('app.allow_reset', true) IS DISTINCT FROM 'on' THEN
    RAISE EXCEPTION 'refusing to empty database %: app.allow_reset is not on',
      current_database();
  END IF;

  SELECT string_agg(format('%I.%I', n.nspname, c.relname), ', ' ORDER BY c.oid)
    INTO tables
    FROM pg_class c
    JOIN pg_namespace n ON n.oid = c.relnamespace
   WHERE n.nspname = 'public'
     AND c.relkind IN ('r', 'p')      -- ordinary and partitioned tables
     AND NOT c.relispartition         -- partitions follow their parent
     AND c.relname <> ALL (keep);

  IF tables IS NOT NULL THEN
    -- No CASCADE: fail if a kept table references an emptied one.
    EXECUTE 'TRUNCATE ' || tables || ' RESTART IDENTITY';
  END IF;
END $$;
```

Allow it on the test database only, reconnect, and pass the tables that hold seed data or migration history:

```sql
ALTER DATABASE shop_test SET app.allow_reset = 'on';
-- in a new connection:
SELECT reset_test_data(keep => '{plans,schema_migrations}');
```

That `ALTER DATABASE` needs a superuser, because the setting is a custom one. Any other role can run `SET app.allow_reset = 'on'` in the session that does the reset. Without the setting, the function stops before touching a row. It covers the `public` schema only.

### CASCADE can empty the tables you meant to keep

It is tempting to add `CASCADE` when `TRUNCATE` complains about a foreign key. We had a `feature_flags` table with two seed rows and an optional `owner_account` column that was null in both. `TRUNCATE accounts, orders CASCADE` succeeded and left `feature_flags` empty. PostgreSQL follows the constraint, not the data. Without `CASCADE`, the function above fails instead, with `cannot truncate a table referenced in a foreign key constraint`.

### When TRUNCATE hangs

`TRUNCATE` needs an `ACCESS EXCLUSIVE` lock on every table. One forgotten connection that ran a `SELECT` inside an open transaction is enough to block it. Set a limit so the suite fails with an error:

```sql
SET lock_timeout = '500ms';
```

With a leaked transaction open, `TRUNCATE` then failed after half a second with `55P03`. A `DELETE` at the same moment went through.

## 4. Copy a template database

Migrate and seed one database, close it to connections, and copy it whenever a test needs a clean one:

```bash
createdb shop_tpl
psql -d shop_tpl -v ON_ERROR_STOP=1 -f schema.sql -f seed.sql
psql -d postgres -c 'ALTER DATABASE shop_tpl WITH ALLOW_CONNECTIONS false'

# reset, as often as you like
dropdb --if-exists --force shop_test
createdb --template shop_tpl shop_test
```

`ALLOW_CONNECTIONS false` prevents the usual failure. `CREATE DATABASE` [refuses to copy a database that anyone is connected to](https://www.postgresql.org/docs/current/manage-ag-templatedbs.html), and we got `source database "shop_tpl" is being accessed by other users` under both copy strategies.

`--force` disconnects sessions left on the old copy. Without it, one leaked connection makes the drop fail. Your application's pool must reconnect after each reset.

Database settings are not copied. We set `statement_timeout` to five seconds on the template with `ALTER DATABASE`, and the copy came up with no timeout. Reapply such settings after each copy. That includes `app.allow_reset` from the previous section.

### WAL_LOG or FILE_COPY?

`WAL_LOG` is the default and suits small templates. [`FILE_COPY`](https://www.postgresql.org/docs/current/sql-createdatabase.html) avoids writing every block to the log but forces checkpoints. For `CREATE DATABASE` alone, with `fsync=off`, medians of nine runs were:

| Template size | `WAL_LOG` | `FILE_COPY` |
| --- | --- | --- |
| 8 MB | 26 ms | 41 ms |
| 106 MB | 201 ms | 147 ms |
| 565 MB | 1,386 ms | 662 ms |

Select it with `createdb --strategy file_copy`. PostgreSQL 18 adds a [`file_copy_method`](https://www.postgresql.org/docs/18/runtime-config-resource.html#GUC-FILE-COPY-METHOD) setting that can clone files where the operating system supports it, which we have not tested. Keeping the template small helps more than either strategy.

### Tools that do this for you

- [pgtestdb](https://github.com/peterldowns/pgtestdb) gives each Go test its own database from a template and reruns migrations only when they change.
- [IntegreSQL](https://github.com/allaboutapps/integresql) is a server that keeps a pool of ready copies, for any language that can call a REST API.
- [Testcontainers for Go](https://golang.testcontainers.org/modules/postgres/#using-snapshots) can snapshot and restore the database inside its container.

If you need a clean database for every single test, start with one of these or with plain `createdb`. A new cluster per test is too slow for that job.

## Where a fresh cluster fits

All four resets work inside one server, so parallel jobs still share its roles, settings and connection limit. One job's `TRUNCATE` also empties the tables another job is reading if both use the same database.

The open-source [PGSandbox runner](https://github.com/LVTD-LLC/pgsandbox) works one level up. It builds a stopped cluster from your SQL files once, then gives each CI job, test shard or coding agent its own copy, with its own roles and settings. With the 50-table schema, creating a copy took a median of 0.9 seconds and deleting it another 0.9, over 11 runs on the same machine with `fsync` on. That is fine once per job and far too slow once per test.

So use both layers: one copy per job, and a fast reset between the tests inside it.

```bash
./pgsandbox build shop-v1 schema.sql seed.sql reset.sql
run=$(./pgsandbox create shop-v1 --ttl 900)
id=$(jq -r .id <<<"$run")
trap './pgsandbox delete "$id"' EXIT
export DATABASE_URL=$(jq -r .url <<<"$run")   # never log it
pytest -q
```

Here `reset.sql` holds the function from section 3. The `sandbox` role is not a superuser, so your tests run `SET app.allow_reset = 'on'` on their own connection before calling it. Rollback, `DELETE` and `TRUNCATE` all work in a copy. Template databases do not, because the role cannot create databases. The [runner guide](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md) covers installation, and [running integration tests in a disposable database](/blog/run-integration-tests-disposable-postgres-database) covers shards and CI.

## Common errors

| Error | Cause | Fix |
| --- | --- | --- |
| `cannot truncate a table referenced in a foreign key constraint` | A referencing table is missing from the list | Name it in the same `TRUNCATE` |
| `canceling statement due to lock timeout` | Another session holds the table | Close leaked transactions |
| `database is being accessed by other users` | Open connection to the test database | `dropdb --force` |
| `source database is being accessed by other users` | Open connection to the template | `ALLOW_CONNECTIONS false` |
| `permission denied to copy database` | Not the template's owner | Mark it `IS_TEMPLATE true`, or copy as the owner |

## FAQ

### Is TRUNCATE faster than DELETE in Postgres?

For large tables, yes. For the small tables most tests create, no. With 16 rows in a 50-table schema, `DELETE` took 33 ms and `TRUNCATE` took 109 ms. With 100,000 extra rows in a referenced table, `DELETE` took 3.6 seconds and `TRUNCATE` stayed at about 105 ms.

### How do I truncate all tables in a Postgres schema?

Build one `TRUNCATE` statement that names every table, as `reset_test_data` does above. Truncating them one at a time fails as soon as a table is referenced by another.

### Does rolling back reset auto-increment IDs?

No. Use `TRUNCATE ... RESTART IDENTITY` or a template copy if a test depends on exact IDs. It is better to write tests that do not.

### Can parallel tests share one database?

With rollback, often, since uncommitted rows stay invisible to other connections. Unique values and locks can still collide. With `DELETE` or `TRUNCATE`, no. Give each worker its own database. [Creating a test database that matches production](/blog/how-to-create-postgres-test-database-agent-sql) covers the setup.

## How we tested

On December 22, 2026, we ran PostgreSQL 17.12 on Linux with default settings except `fsync`, in throwaway clusters reached over a Unix socket. The client was psycopg on Python 3.14. The order of the resets was shuffled in each round, and we checked that every table was empty after each one. PGSandbox runner figures are for commit 76a9353. We did not test PostgreSQL 18, the hosted PGSandbox API or the third-party tools listed above. What we say about those tools comes from their own documentation, read the same day.
