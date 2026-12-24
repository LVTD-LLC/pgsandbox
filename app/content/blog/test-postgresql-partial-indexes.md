+++
title = "How to Test PostgreSQL Partial Indexes"
slug = "test-postgresql-partial-indexes"
description = "Test a PostgreSQL partial index by checking the installed predicate, the rows it covers, positive and negative query plans, and unique-index transitions in a fresh database."
author = "PGSandbox Team"
date = "2026-08-06"
draft = false
+++
To test a PostgreSQL partial index, check five things: the predicate the migration actually installed, which rows fall inside it, that an eligible query can use the index, that an ineligible query does not, and what happens when writes move rows across the predicate. Run those checks against a fresh database with representative data, so every run starts from the same state.

One `EXPLAIN` screenshot is not enough. It can pass because the table is tiny, the statistics are stale, or the test query repeats the predicate while the application query does not. A unique partial index can also look right on reads and still fail on a status change your test never tried.

*Published August 6, 2026. Updated December 18, 2026.*

## What a partial index promises

A partial index stores entries only for rows that satisfy its `WHERE` predicate. The [PostgreSQL partial-index documentation](https://www.postgresql.org/docs/current/indexes-partial.html) describes two jobs it can do: shrink the index for selected queries, and enforce uniqueness over only the qualifying rows.

PostgreSQL decides at planning time whether a query may use a partial index. The query's conditions must imply the index predicate. The planner recognises direct matches and some simple inequalities, but it is not a general theorem prover. One consequence from the docs: a parameterised clause cannot imply a fixed predicate for every possible parameter value.

The examples below use this migration:

```sql
CREATE TABLE jobs (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    tenant_id integer NOT NULL,
    external_id text NOT NULL,
    status text NOT NULL CHECK (status IN ('queued', 'running', 'completed'))
);

CREATE UNIQUE INDEX jobs_active_external_id_unique
ON jobs (tenant_id, external_id)
WHERE status IN ('queued', 'running');
```

A query with `status IN ('queued', 'running')` is eligible. A query for `status = 'completed'` is outside the indexed set, and a query that omits `status` cannot assume the row is active. Both make useful negative controls.

Keep three claims apart in a review:

| Claim | What proves it |
| --- | --- |
| The migration created the intended index | `pg_index`, `pg_get_indexdef`, `pg_get_expr` |
| A query is eligible to use it | Its conditions imply the installed predicate |
| The planner chose it for this data | A JSON `EXPLAIN` plan names the index |

An eligible query does not have to use the index. On a small table, or when a query returns much of the relation, a sequential scan can be the right plan. The [EXPLAIN guide](https://www.postgresql.org/docs/current/using-explain.html) warns against extrapolating plans from toy-sized tables.

## Check the installed predicate

Apply the repository's real migration, not similar DDL written inside the test. Then read the catalog by index name:

```sql
SELECT
    am.amname AS access_method,
    i.indisunique,
    i.indisready,
    i.indisvalid,
    pg_get_indexdef(i.indexrelid) AS index_definition,
    pg_get_expr(i.indpred, i.indrelid) AS index_predicate
FROM pg_catalog.pg_index AS i
JOIN pg_catalog.pg_class AS idx ON idx.oid = i.indexrelid
JOIN pg_catalog.pg_am AS am ON am.oid = idx.relam
WHERE i.indexrelid = 'public.jobs_active_external_id_unique'::regclass;
```

On PostgreSQL 17 this returns `btree`, unique, ready and valid, with the predicate stored in normalised form:

```text
(status = ANY (ARRAY['queued'::text, 'running'::text]))
```

Assert that normalised text, not the string you wrote in the migration. The [`pg_index` reference](https://www.postgresql.org/docs/current/catalog-pg-index.html) defines `indpred` as the partial-index predicate and separates `indisready` (writes maintain the index) from `indisvalid` (queries may use it). Checking only the index name misses a concurrent build that an interrupted migration left invalid.

The predicate should also match the application's definition of "active". If the application later adds a `retrying` status and the migration does not, the index stays valid while plans and uniqueness quietly diverge from the business rule.

## A five-step test harness

This Psycopg script assumes the migration above has already run. It seeds data, then checks the declaration, membership, eligible plan, negative control and write boundary. Each step matches one of the checks in the first paragraph.

```python
import os

import psycopg
from psycopg import errors

INDEX = "jobs_active_external_id_unique"
PREDICATE = "(status = ANY (ARRAY['queued'::text, 'running'::text]))"


def explain(conn, sql, params=()):
    row = conn.execute("EXPLAIN (FORMAT JSON, COSTS FALSE) " + sql, params).fetchone()
    return row[0][0]["Plan"]


def index_names(node):
    names = {node["Index Name"]} if "Index Name" in node else set()
    for child in node.get("Plans", []):
        names |= index_names(child)
    return names


def expect_unique_violation(conn, sql, params=()):
    try:
        conn.execute(sql, params)
    except errors.UniqueViolation as exc:
        assert exc.sqlstate == "23505"
        assert exc.diag.constraint_name == INDEX
        return
    raise AssertionError("expected a partial unique-index violation")


with psycopg.connect(os.environ["DATABASE_URL"], autocommit=True) as conn:
    # 1. Declaration: what the migration installed.
    method, unique, ready, valid, definition, predicate = conn.execute(
        """
        SELECT am.amname, i.indisunique, i.indisready, i.indisvalid,
               pg_get_indexdef(i.indexrelid), pg_get_expr(i.indpred, i.indrelid)
        FROM pg_index i
        JOIN pg_class idx ON idx.oid = i.indexrelid
        JOIN pg_am am ON am.oid = idx.relam
        WHERE i.indexrelid = 'public.jobs_active_external_id_unique'::regclass
        """
    ).fetchone()
    assert (method, unique, ready, valid) == ("btree", True, True, True)
    assert "(tenant_id, external_id)" in definition
    assert predicate == PREDICATE

    # 2. Membership: representative rows on both sides of the predicate.
    conn.execute(
        """
        INSERT INTO jobs (tenant_id, external_id, status)
        SELECT (n % 50) + 1, 'completed-' || n, 'completed'
        FROM generate_series(1, 20000) AS n
        """
    )
    conn.execute(
        """
        INSERT INTO jobs (tenant_id, external_id, status)
        VALUES (7, 'active-7', 'queued'), (8, 'active-8', 'running')
        """
    )
    conn.execute("ANALYZE jobs")
    active = "SELECT count(*) FROM jobs WHERE status IN ('queued', 'running')"
    assert conn.execute(active).fetchone()[0] == 2

    # 3. Eligible plan: the query implies the predicate.
    eligible = explain(
        conn,
        """
        SELECT id FROM jobs
        WHERE tenant_id = %s AND external_id = %s
          AND status IN ('queued', 'running')
        """,
        (7, "active-7"),
    )
    assert INDEX in index_names(eligible)

    # 4. Negative control: a row outside the predicate.
    ineligible = explain(
        conn,
        """
        SELECT id FROM jobs
        WHERE tenant_id = %s AND external_id = %s AND status = 'completed'
        """,
        (7, "completed-6"),
    )
    assert INDEX not in index_names(ineligible)

    # 5. Mutation boundary: rows entering the indexed set.
    expect_unique_violation(
        conn,
        "INSERT INTO jobs (tenant_id, external_id, status) VALUES (%s, %s, 'running')",
        (7, "active-7"),
    )
    conn.execute(
        "INSERT INTO jobs (tenant_id, external_id, status) "
        "VALUES (7, 'active-7', 'completed')"
    )
    expect_unique_violation(
        conn,
        """
        UPDATE jobs SET status = 'queued'
        WHERE tenant_id = 7 AND external_id = 'active-7' AND status = 'completed'
        """,
    )
    rows = conn.execute(
        "SELECT tenant_id, external_id, status FROM jobs "
        "WHERE external_id = 'active-7' ORDER BY status"
    ).fetchall()
    assert rows == [(7, "active-7", "completed"), (7, "active-7", "queued")]

print("partial-index proof passed")
```

The harness runs `ANALYZE` after seeding because the planner needs fresh statistics. The [`ANALYZE` reference](https://www.postgresql.org/docs/current/sql-analyze.html) notes that its samples are approximate, so the script asserts the index name in the plan tree, never costs or timings.

Duplicate checks branch on SQLSTATE `23505`. The [error-code appendix](https://www.postgresql.org/docs/current/errcodes-appendix.html) recommends stable codes over localised message text. Psycopg exposes the violated index through `exc.diag.constraint_name`.

The script also expects an empty `jobs` table. Run it a second time against the same database and the seed insert fails with a duplicate key. That is intended: each run needs a fresh copy.

### Cover every transition

For a unique partial index, test at least these moves:

| Transition | Expected result |
| --- | --- |
| Outside to outside | No partial uniqueness check |
| Outside to inside, no conflict | Row enters the indexed set |
| Outside to inside, with conflict | `23505`; the row stays outside |
| Inside to outside | The key becomes free for another qualifying row |
| Qualifying insert with a duplicate key | `23505` naming the partial index |

These cases tell you more than index size does. They show the business rule holds as rows move through the application's states.

## Keep plan assertions honest

Do not compare exact `EXPLAIN` text. Plans are trees, and node details change across versions, data and statistics samples. Use `FORMAT JSON`, walk the tree, and assert only what you need: the index appears for the eligible query and is absent from the negative control.

Do not set `enable_seqscan = off` in the main test. It shows that an index path exists, not that the planner would choose it under normal settings.

Do not seed ten rows and require an index scan. A sequential scan is often correct for a one-page table. Seed enough data, skewed the way production is skewed, to reflect the decision the index was built for.

Do not run `EXPLAIN ANALYZE` on a modifying statement outside a transaction you roll back, because `ANALYZE` executes the statement. Plain `EXPLAIN (FORMAT JSON)` has no side effects. The [Postgres EXPLAIN plan guide](/blog/postgres-explain-plan-agent-sql/) covers plan evidence in more depth.

## Check prepared statements in one session

A plan for a literal query says little about a prepared statement with parameters. With `status = $1`, a generic plan cannot assume the value is `'queued'`, so it cannot use an index whose predicate is `status = 'queued'`. The [PREPARE reference](https://www.postgresql.org/docs/current/sql-prepare.html) explains how PostgreSQL chooses between custom and generic plans, and `plan_cache_mode` lets a test force each one.

Named statements in [node-postgres](https://node-postgres.com/features/queries) belong to one connection, so this script uses a single [`Client`](https://node-postgres.com/apis/client) rather than a pool. It creates its own synthetic table, so run it only against a fresh database:

```js
import assert from 'node:assert/strict';
import pg from 'pg';

// One client: named prepared statements live in a single session.
const client = new pg.Client({ connectionString: process.env.DATABASE_URL });
await client.connect();
const indexName = 'parameter_orders_queued_idx';
const indexes = (node) => [
  ...(node['Index Name'] ? [node['Index Name']] : []),
  ...(node.Plans ?? []).flatMap(indexes),
];
const planOf = async (sql) =>
  (await client.query(`EXPLAIN (FORMAT JSON) ${sql}`)).rows[0]['QUERY PLAN'][0].Plan;

try {
  await client.query(`
    CREATE TABLE parameter_orders (id integer PRIMARY KEY, status text NOT NULL);
    INSERT INTO parameter_orders
      SELECT n, CASE WHEN n <= 100 THEN 'queued' ELSE 'done' END
      FROM generate_series(1, 10000) AS n;
    CREATE INDEX parameter_orders_queued_idx ON parameter_orders (id)
      WHERE status = 'queued';
    ANALYZE parameter_orders;
  `);
  const byStatus = {
    name: 'queued_by_status',
    text: 'SELECT id FROM parameter_orders WHERE status = $1',
    values: ['queued'],
  };
  const expected = Array.from({ length: 100 }, (_, i) => i + 1);

  for (const mode of ['force_custom_plan', 'force_generic_plan']) {
    // mode is a constant in this file, never user input.
    await client.query(`SET plan_cache_mode = ${mode}`);
    const { rows } = await client.query(byStatus);
    assert.deepEqual(rows.map((r) => r.id).sort((a, b) => a - b), expected);
    const plan = await planOf(`EXECUTE queued_by_status('queued')`);
    assert.equal(indexes(plan).includes(indexName), mode === 'force_custom_plan');
    console.log({ mode, scan: plan['Node Type'], indexes: indexes(plan) });
  }

  // A fixed predicate in the SQL text stays eligible even as a generic plan.
  const fixed = await client.query({
    name: 'queued_fixed_predicate',
    text: "SELECT id FROM parameter_orders WHERE status = 'queued' AND id = $1",
    values: [7],
  });
  assert.deepEqual(fixed.rows, [{ id: 7 }]);
  const fixedPlan = await planOf('EXECUTE queued_fixed_predicate(7)');
  assert.ok(indexes(fixedPlan).includes(indexName));
} finally {
  await client.end();
}
```

With pg 8.23.1 on PostgreSQL 17.12, the forced custom plan used an index-only scan on `parameter_orders_queued_idx`, and the forced generic plan used a sequential scan. Moving `status = 'queued'` into the SQL text kept the index usable with a bound `id`. Both paths returned the expected rows.

Forced modes are for diagnosis only. Which plan your application gets in `auto` mode depends on its query, parameters and data, so repeat this with your real query before drawing conclusions. Never splice literal values into untrusted SQL to make a plan test pass.

## Run it in a fresh copy with PGSandbox

Both scripts read `DATABASE_URL` and need a database nobody else is touching. The open-source [PGSandbox runner](https://github.com/LVTD-LLC/pgsandbox) gives each run its own PostgreSQL cluster copied from a template you build once:

```bash
export PGBIN=/usr/lib/postgresql/17/bin
./pgsandbox build jobs-v1 migrations/*.sql        # once per template version
run=$(./pgsandbox create jobs-v1 --ttl 900)       # prints {"id","url","expires"}
id=$(jq -r .id <<<"$run")
trap './pgsandbox delete "$id"' EXIT
export DATABASE_URL=$(jq -r .url <<<"$run")       # never log it
uv run --with 'psycopg[binary]' python tests/partial_index_proof.py
```

`build` runs each migration file in order as the non-superuser `sandbox` role and stops on the first error, so the template holds the real migration, not a copy of it. `create` copies the stopped template cluster, starts it on a private Unix socket with no TCP listener, and prints the connection URL. The `trap` deletes the run whether the test passes or fails. If the script dies before that, `--ttl` (default three hours) deletes the run at its deadline, and a `pgsandbox reap` cron entry covers reboots. See the [runner guide](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md) for details.

Template names cannot be rebuilt. When the migration changes, for example to add a `retrying` status, build `jobs-v2`. Each copy is independent, so a failed run cannot leak rows into the next one. Because a run is a whole cluster, `plan_cache_mode` and other settings stay inside that run.

Limits to know:

- The runner is Linux only and built for one trusted account. Use synthetic data, never production rows or secrets.
- The `sandbox` role is not a superuser and cannot run `CREATE DATABASE`. Tests that need several databases need another approach.
- Template extensions are limited to pgcrypto, citext, hstore and uuid-ossp.

To run without local PostgreSQL, the hosted beta at pgsandbox.dev uses the same pattern through the `./pg-cloud` wrapper. Upload the migration as a hosted template through the API first. The wrapper then sets `DATABASE_URL` for the child command and asks for deletion when it exits, even if the tests fail:

```bash
./pg-cloud --template jobs-v1 --ttl 900 -- \
  uv run --with 'psycopg[binary]' python tests/partial_index_proof.py
```

The beta allows three live databases and five stored templates per account. See the [API docs](/docs/api) for its other limits. A coding agent can build templates and start databases through the [MCP server](/docs/mcp), or you can hand a trusted agent a short-lived URL from the runner. [Getting started](/docs/getting-started) and [templates](/docs/templates) cover setup.

## Read a failure

| Failed check | Likely cause |
| --- | --- |
| Definition or predicate differs | Migration drift, wrong key order, or a stale idea of "active" |
| `indisready` or `indisvalid` is false | Interrupted concurrent index build |
| Qualifying count differs | Fixture misses the predicate, or the database was not fresh |
| Eligible query misses the index | Query does not imply the predicate, stale statistics, or too little data |
| Negative control uses the index | Wrong index name or wrong control condition |
| Duplicate qualifying row succeeds | Index not unique, predicate excludes the row, or migration not applied |

Fix declaration failures first. A plan means little if the installed index is not the one the migration was supposed to create.

## FAQ

### How do I check whether an index is partial?

Query `pg_index.indpred`. A non-null value means the index is partial. `pg_get_expr(indpred, indrelid)` renders the predicate and `pg_get_indexdef(indexrelid)` shows the full definition.

### Why is PostgreSQL not using my partial index?

The query may not imply the predicate, a parameter may hide the value at planning time, the table may be small, or statistics may be stale. Check the installed predicate, seed representative data, run `ANALYZE`, and read a JSON plan without disabling sequential scans.

### Why use a disposable database?

The test applies real DDL, seeds planner-relevant data and triggers uniqueness errors on purpose. A [database sandbox](/blog/what-is-database-sandbox/) gives each run a clean starting state and removes it afterwards. For running a whole suite this way, see [integration tests against a disposable Postgres database](/blog/run-integration-tests-disposable-postgres-database/).

*Tested December 18, 2026 with PostgreSQL 17.12 through the PGSandbox runner, Python psycopg 3 and node-postgres 8.23.1.*
