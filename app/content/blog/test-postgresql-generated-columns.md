+++
title = "How to Test PostgreSQL Generated Columns"
slug = "test-postgresql-generated-columns"
description = "Test PostgreSQL generated columns: check the installed expression and stored or virtual kind, rejected direct writes, recomputation, trigger timing and each supported major, in a fresh database."
author = "PGSandbox Team"
date = "2026-08-05"
draft = false
+++
Test PostgreSQL generated columns by proving five boundaries: the exact expression and storage kind the migration installed, rejection of direct writes, recomputation after base-column changes, interaction with `BEFORE` and `AFTER` triggers, and behavior on every PostgreSQL major you support. Run those checks against the real migration in a fresh database that nobody else is touching.

A test that selects one expected value proves one example. It still passes when the migration installed the wrong expression, when PostgreSQL 18 silently made the column virtual, or when a trigger rewrites a base column at the wrong moment.

*Published August 5, 2026. Updated December 19, 2026.*

The workflow:

1. Apply the repository's real migration and inspect the generation expression and its stored or virtual kind.
2. Prove an explicit value is rejected with SQLSTATE `428C9`, while `DEFAULT` is accepted.
3. Insert and update fixed base values, then assert exact generated values and the final rows.
4. If triggers touch the table, prove which values each trigger sees.
5. Repeat on each supported PostgreSQL major, in a database that is deleted afterwards.

## What PostgreSQL generated columns do

A generated column derives its value from other columns in the same row. PostgreSQL owns that value: an application changes the base columns, and PostgreSQL computes the generated result from the declared expression.

PostgreSQL 18 supports two kinds. A **stored** generated column is computed during `INSERT` or `UPDATE` and occupies table storage. A **virtual** generated column is computed when read and occupies no storage. The current [generated-column documentation](https://www.postgresql.org/docs/18/ddl-generated-columns.html) also records a version-sensitive change: PostgreSQL 18 makes virtual generation the default when `VIRTUAL` or `STORED` is omitted. PostgreSQL 12 through 17 support stored generated columns, so portable migrations should state `STORED` explicitly when that is the intended contract.

Generated columns differ from defaults in ways a test should expose:

| Property | Column default | Generated column |
| --- | --- | --- |
| Evaluation | Once when an omitted value is inserted | On every relevant write for stored columns; on read for virtual columns |
| May reference sibling columns | No | Yes, within the same row |
| Caller may override the value | Yes | No; only `DEFAULT` is accepted as an explicit placeholder |
| Volatile expressions | Allowed | Not allowed; generation expressions use immutable functions |
| May reference another generated column | Not applicable | No |

The restriction matters during review. A migration may look correct while using a function PostgreSQL considers volatile, referencing another generated column, or relying on a user-defined function that a PostgreSQL 18 virtual column cannot use. A migration test should fail at DDL application before the behavior cases run.

### Generated values have an execution boundary

Generated values are not available at every point in a write. PostgreSQL documents that base-column changes made by a row-level `BEFORE` trigger affect the generated result. Stored generated columns are then computed before row-level `AFTER` triggers, so an `AFTER` trigger can inspect the final stored value.

Virtual columns are different: PostgreSQL does not compute them while triggers fire. Trigger code should not read a virtual generated value from `NEW` or `OLD`. This makes a migration from stored to virtual more than a storage choice when trigger functions depend on the generated field.

The companion [PostgreSQL trigger testing guide](/blog/test-postgresql-triggers/) covers the broader declaration, firing-matrix, side-effect, and rollback checks. Add the generation boundary here when the trigger reads or changes a row involved in a generation expression.

## The Generation Boundary Proof

A reviewable generated-column test should answer five questions:

| Field | Question | Evidence |
| --- | --- | --- |
| Declaration | What did the migration install? | Exact column identity, expression, and `stored` or `virtual` kind |
| Write protection | Does PostgreSQL remain the only writer? | SQLSTATE `428C9` for an explicit value; successful `DEFAULT` control |
| Derivation | Does every relevant base-column change produce the exact result? | Fixed insert/update fixtures and ordered final rows |
| Execution boundary | Do trigger changes feed generation at the documented time? | `BEFORE` base rewrite plus stored-value observation in `AFTER` |
| Compatibility | Does the DDL mean the same thing on every supported major? | Per-major migration and behavior result, with explicit handling of PostgreSQL 18 virtual columns |

Most examples stop after `SELECT` returns a calculated value. The proof separates schema identity, write authority, value derivation, trigger timing, and server-version behavior so one passing assertion cannot hide a different broken boundary.

## 1. Inspect the installed generated column

Run the repository's real migration first. Recreating a similar table inside the test proves the example DDL, not the migration under review. The [database migration testing workflow](/blog/database-migration-testing-agent-pr/) shows how to apply the real upgrade path and retain compact evidence before an agent opens a PR.

Start with the portable information-schema view:

```sql
SELECT
    table_schema,
    table_name,
    column_name,
    data_type,
    is_generated,
    generation_expression
FROM information_schema.columns
WHERE table_schema = 'public'
  AND table_name = 'generated_orders'
  AND column_name = 'net_amount';
```

The expected `is_generated` value is `ALWAYS`. Assert the normalized expression rather than checking only that it is non-null. A missing tax term, an unintended cast, or changed rounding rule is a schema change even if the column is still generated.

`information_schema.columns` does not distinguish stored from virtual. For that PostgreSQL-specific boundary, inspect `pg_attribute.attgenerated`. The PostgreSQL 18 [`pg_attribute` catalog](https://www.postgresql.org/docs/18/catalog-pg-attribute.html) defines `s` as stored and `v` as virtual:

```sql
SELECT
    n.nspname AS schema_name,
    c.relname AS table_name,
    a.attname AS column_name,
    a.attgenerated AS generation_kind,
    pg_get_expr(d.adbin, d.adrelid) AS generation_expression
FROM pg_catalog.pg_attribute AS a
JOIN pg_catalog.pg_class AS c
  ON c.oid = a.attrelid
JOIN pg_catalog.pg_namespace AS n
  ON n.oid = c.relnamespace
LEFT JOIN pg_catalog.pg_attrdef AS d
  ON d.adrelid = a.attrelid
 AND d.adnum = a.attnum
WHERE n.nspname = 'public'
  AND c.relname = 'generated_orders'
  AND a.attname = 'net_amount'
  AND a.attnum > 0
  AND NOT a.attisdropped;
```

Match schema, table, and column explicitly. A loose query can pass against an old test table or another schema on the search path.

## 2. Run a deterministic generated-column test

Put the column in the migration, not in the test. This is the migration used below:

```sql
CREATE TABLE generated_orders (
    id integer PRIMARY KEY,
    unit_price numeric(12, 2) NOT NULL,
    quantity integer NOT NULL,
    discount numeric(12, 2) NOT NULL DEFAULT 0,
    net_amount numeric(12, 2)
        GENERATED ALWAYS AS ((unit_price * quantity) - discount) STORED
);
```

The Psycopg harness reads `DATABASE_URL` and asserts against whatever the migration installed:

```python
import os
from decimal import Decimal

import psycopg
from psycopg import errors

DATABASE_URL = os.environ["DATABASE_URL"]


def declaration(conn):
    return conn.execute(
        """
        SELECT i.is_generated, i.generation_expression, a.attgenerated
        FROM information_schema.columns AS i
        JOIN pg_catalog.pg_namespace AS n ON n.nspname = i.table_schema
        JOIN pg_catalog.pg_class AS c
          ON c.relnamespace = n.oid AND c.relname = i.table_name
        JOIN pg_catalog.pg_attribute AS a
          ON a.attrelid = c.oid AND a.attname = i.column_name
        WHERE i.table_schema = 'public'
          AND i.table_name = 'generated_orders'
          AND i.column_name = 'net_amount'
        """
    ).fetchone()


def expect_direct_write_rejection(conn):
    try:
        conn.execute(
            """
            INSERT INTO generated_orders
                (id, unit_price, quantity, discount, net_amount)
            VALUES (1, 10.00, 3, 2.00, 999.00)
            """
        )
    except errors.GeneratedAlways as exc:
        return exc.sqlstate
    raise AssertionError("expected SQLSTATE 428C9")


def prove_derivation(conn):
    inserted = conn.execute(
        """
        INSERT INTO generated_orders
            (id, unit_price, quantity, discount, net_amount)
        VALUES (2, 10.00, 3, 2.00, DEFAULT)
        RETURNING net_amount
        """
    ).fetchone()
    assert inserted[0] == Decimal("28.00")

    updated = conn.execute(
        """
        UPDATE generated_orders
        SET quantity = 5, discount = 7.50
        WHERE id = 2
        RETURNING net_amount
        """
    ).fetchone()
    assert updated[0] == Decimal("42.50")


with psycopg.connect(DATABASE_URL, autocommit=True, connect_timeout=5) as conn:
    generated, expression, kind = declaration(conn)
    assert generated == "ALWAYS"
    assert kind == "s"
    assert expression == "((unit_price * (quantity)::numeric) - discount)", expression

    assert expect_direct_write_rejection(conn) == "428C9"
    prove_derivation(conn)

    rows = conn.execute(
        "SELECT id, unit_price, quantity, discount, net_amount"
        " FROM generated_orders ORDER BY id"
    ).fetchall()
    assert rows == [(2, Decimal("10.00"), 5, Decimal("7.50"), Decimal("42.50"))]

print("generated-column-proof: ok")
```

Note the expression assertion. PostgreSQL stores a normalized form, so the declared `(unit_price * quantity) - discount` comes back as `((unit_price * (quantity)::numeric) - discount)`, with the implicit cast made explicit. Assert that exact string. A test that only checks that the column names appear would pass after someone changed `-` to `+`.

The failed direct insert uses a different id from the valid row. The final-state assertion therefore proves two things: PostgreSQL rejected the caller's value, and the failing statement left no partial row behind.

Psycopg maps SQLSTATE `428C9` to `GeneratedAlways`. Checking the SQLSTATE keeps the assertion stable across message wording and localization. PostgreSQL's [`INSERT` reference](https://www.postgresql.org/docs/18/sql-insert.html) permits `DEFAULT` for a generated column, but that keyword only requests normal computation; it does not override the expression.

### Cover expression edge cases, not random values

Choose fixtures at semantic boundaries in the real expression:

- nullability transitions if any base input can be null;
- zero, negative, and maximum accepted values for numeric expressions;
- rounding boundaries for `numeric` calculations;
- time-zone or collation cases when immutable built-in functions depend on those types;
- every branch of a `CASE` expression;
- updates that change one dependency at a time, plus an unrelated-column update.

Use fixed expected results. Randomized property tests can add coverage, but they should not replace a small table of reviewable examples tied to the business rule.

## 3. Test generated columns with BEFORE and AFTER triggers

Add a trigger case only when the migrated table has triggers or the change introduces one. The goal is to prove ordering, not that both features exist.

PostgreSQL's [trigger behavior documentation](https://www.postgresql.org/docs/18/trigger-definition.html) says stored generated columns are computed after row-level `BEFORE` triggers and before row-level `AFTER` triggers. This script checks exactly that, inside a transaction it rolls back:

```sql
BEGIN;
CREATE TABLE generated_audit (order_id integer, net_amount numeric(12, 2));

CREATE FUNCTION cap_discount() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    NEW.discount := least(NEW.discount, 5.00);
    RETURN NEW;
END;
$$;

CREATE FUNCTION audit_net_amount() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO generated_audit VALUES (NEW.id, NEW.net_amount);
    RETURN NULL;
END;
$$;

CREATE TRIGGER cap_discount BEFORE INSERT OR UPDATE ON generated_orders
    FOR EACH ROW EXECUTE FUNCTION cap_discount();
CREATE TRIGGER audit_net_amount AFTER INSERT OR UPDATE ON generated_orders
    FOR EACH ROW EXECUTE FUNCTION audit_net_amount();

INSERT INTO generated_orders (id, unit_price, quantity, discount)
VALUES (10, 10.00, 3, 9.00)
RETURNING discount, net_amount;

SELECT order_id, net_amount FROM generated_audit;
ROLLBACK;
```

The `BEFORE` trigger caps the discount at 5.00, so the inserted row returns `discount = 5.00` and `net_amount = 25.00`, not 21.00. The `AFTER` trigger records 25.00 too, which proves it saw the final stored value computed from the adjusted base row. Run it with `psql "$DATABASE_URL" -X -v ON_ERROR_STOP=1 -f trigger_proof.sql` and compare the output, or port the same assertions into the Python harness.

Do not read the new generated value in a `BEFORE` trigger. It has not been computed yet, and anything assigned to it directly is overwritten.

Virtual generated columns are different: PostgreSQL does not compute them while triggers fire, so trigger code should not read a virtual field from `NEW` or `OLD`. Recompute from the base columns inside the trigger only when duplicating the rule is an intentional, reviewed tradeoff. This is why a stored-to-virtual migration can keep every query result correct while breaking an `AFTER` trigger that used the stored value.

## 4. Test stored and virtual columns on supported PostgreSQL versions

PostgreSQL 18 introduced virtual generated columns and made virtual the default. Treat that as a compatibility boundary in any project supporting more than one major.

Use an explicit matrix:

| Migration intent | PostgreSQL 12-17 | PostgreSQL 18 |
| --- | --- | --- |
| Stored value | Declare `STORED`; expect catalog kind `s` | Declare `STORED`; expect catalog kind `s` |
| Virtual value | Unsupported; migration should reject or skip by policy | Declare `VIRTUAL`; expect catalog kind `v` |
| Kind omitted | Avoid in cross-major migrations | Defaults to virtual; test this only when intentional |

Run the real migration separately for each supported major. Do not infer PostgreSQL 17 compatibility from a passing PostgreSQL 18 job. The same unqualified `GENERATED ALWAYS AS (...)` text has a different availability and default-kind story at that boundary.

Virtual columns have stricter expression rules in PostgreSQL 18: they cannot use user-defined functions or types, including indirect use through operators or casts. Stored columns do not have that particular restriction. If a migration changes kind, the test must apply the DDL on a clean database rather than checking only runtime values on an already-migrated schema.

## 5. Run the proof in a fresh copy with PGSandbox

The harness and trigger script apply DDL, send a forbidden write on purpose and install test triggers. They need a database that starts from the same state on every run. The open-source [PGSandbox runner](https://github.com/LVTD-LLC/pgsandbox) gives each run its own PostgreSQL cluster copied from a template you build once:

```bash
export PGBIN=/usr/lib/postgresql/17/bin
./pgsandbox build orders-v1 migrations/*.sql       # once per template version
run=$(./pgsandbox create orders-v1 --ttl 900)      # prints {"id","url","expires"}
id=$(jq -r .id <<<"$run")
trap './pgsandbox delete "$id"' EXIT
export DATABASE_URL=$(jq -r .url <<<"$run")        # never log it
uv run --with 'psycopg[binary]' python tests/generated_column_proof.py
psql "$DATABASE_URL" -X -v ON_ERROR_STOP=1 -f tests/trigger_proof.sql
```

`build` runs each migration file in order as the non-superuser `sandbox` role and stops on the first error, so a generation expression that PostgreSQL rejects fails the build before any behavior test runs. `create` copies the stopped template cluster, starts it on a private Unix socket with no TCP listener, and prints the connection URL. The `trap` deletes the run whether the tests pass or fail. If the script dies first, `--ttl` (default three hours) deletes the run at its deadline. See the [runner guide](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md) for the cron fallback.

For the version matrix, build one template per major by pointing `PGBIN` at that major's server binaries, for example `orders-v1-pg17` and `orders-v1-pg18`. Template names cannot be rebuilt, so a changed migration also needs a new name. The runner's CI covers PostgreSQL 13 to 18, but generated columns need 12 or later and virtual ones need 18.

Limits to know:

- The runner is Linux only and built for one trusted account. Use synthetic data, never production rows or secrets.
- The `sandbox` role is not a superuser and cannot run `CREATE DATABASE`.
- Template extensions are limited to pgcrypto, citext, hstore and uuid-ossp.

To test a major you have not installed, the hosted beta at pgsandbox.dev offers PostgreSQL 13 to 18 through the `./pg-cloud` wrapper. It sets `DATABASE_URL` for the child command and asks for deletion when the command exits, even if it fails:

```bash
./pg-cloud --version 18 -- sh -c \
  'psql "$DATABASE_URL" -X -v ON_ERROR_STOP=1 -f migrations/0001_orders.sql &&
   uv run --with "psycopg[binary]" python tests/generated_column_proof.py'
```

The beta allows three live databases and five stored templates per account; the [API docs](/docs/api) list the other limits. A coding agent can build templates and start databases through the [MCP server](/docs/mcp). [Getting started](/docs/getting-started) and [templates](/docs/templates) cover setup.

### Interpret each failed boundary

| Failed assertion | Likely problem |
| --- | --- |
| Expression or kind differs | Migration drift, implicit PostgreSQL 18 virtual default, or wrong schema selected |
| Explicit value does not return `428C9` | Test targeted a normal or identity column, or used the wrong insert path |
| Insert value is wrong | Expression, type coercion, null behavior or rounding differs |
| Update does not recompute | Column is not generated, or a dependency is missing from the expression |
| `AFTER` audit differs | Trigger ordering or stored/virtual assumption is wrong |
| One server major rejects the DDL | Unsupported kind, function or type restriction, or version-specific syntax |
| Final state has extra rows | A failed case leaked state, or the database was not fresh |

Fix declaration failures first. Runtime assertions mean little against a column the migration did not intend to install.

## PR-ready generated-column proof

Keep the review note short enough to verify:

```text
Generated-column proof
- target: PostgreSQL 17 and 18, fresh copy per run
- migration: applied the repository's real migration files
- declaration: net_amount, stored (attgenerated = s), exact expression matched
- write protection: explicit value rejected with SQLSTATE 428C9
- DEFAULT control: accepted and computed normally
- insert/update: exact generated values matched
- trigger boundary: BEFORE base rewrite reflected; AFTER saw stored value
- final state: exact ordered row set
- cleanup: run deleted
```

Add one line per major showing the kind each installed. Link the migration and test file. Do not paste database URLs.

## PostgreSQL generated column testing FAQ

### How do I check whether a PostgreSQL column is generated?

Query `information_schema.columns` and inspect `is_generated` and `generation_expression`. Query `pg_attribute.attgenerated` when the test must distinguish stored (`s`) from virtual (`v`) generation.

### Can an INSERT provide a value for a generated column?

Not an explicit value. PostgreSQL accepts the `DEFAULT` keyword, which requests normal generation. An explicit value fails with SQLSTATE `428C9` (`generated_always`).

### When does PostgreSQL recompute a generated column?

A stored generated column is computed when a row is inserted or updated. A virtual generated column is computed when it is read. Callers cannot override either.

### Can a BEFORE trigger read a generated column?

Not the new value. Stored generated columns are computed after `BEFORE` triggers, and virtual ones are not computed while triggers fire. A base-column change made in a `BEFORE` trigger is reflected in the generated result.

### Are virtual generated columns available before PostgreSQL 18?

No. PostgreSQL 18 introduced virtual generated columns and made virtual the default when the kind is omitted. Migrations that must behave the same across majors should say `STORED` and be tested on each one.

### Why use a disposable database for generated-column tests?

The proof applies real migrations, sends a forbidden write, may install test triggers and runs on several majors. A [database sandbox](/blog/what-is-database-sandbox/) gives each run a clean start and removes it afterwards. For a whole suite, see [integration tests against a disposable Postgres database](/blog/run-integration-tests-disposable-postgres-database/).

*Tested December 19, 2026 with PostgreSQL 17.12 through the PGSandbox runner and Python psycopg 3. PostgreSQL 18 behavior is described from the official documentation.*
