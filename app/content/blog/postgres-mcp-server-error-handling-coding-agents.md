+++
title = "Postgres MCP Server Error Handling for Coding Agents: Branch on SQLSTATE"
slug = "postgres-mcp-server-error-handling-coding-agents"
description = "Handle Postgres errors from any MCP server or test run by branching on SQLSTATE: retry 40001 and 40P01, back off on 55P03, fix the SQL for 42xxx and 23xxx, and reproduce each error in a disposable copy."
author = "PGSandbox Team"
date = "2026-07-09"
draft = false
+++
A coding agent should handle Postgres errors by branching on the five-character SQLSTATE code, not on the message text. Rerun the whole transaction for `40001` and `40P01`, back off on `55P03`, reconnect when the connection itself failed, and stop retrying for class `42`, `22` and `23` errors, because those mean the SQL or the data is wrong. This holds whether the error reaches the agent through an MCP server, a test runner or a migration tool.

The rest of this post gives a routing table, explains the cases that look alike but are not, and shows how to produce every error in it on purpose, in a disposable Postgres copy, so the agent's handling can be tested.

## Why SQLSTATE and not the message

PostgreSQL assigns every server error a five-character SQLSTATE code, and the [errcodes appendix](https://www.postgresql.org/docs/current/errcodes-appendix.html) tells applications to test the code rather than the message text, which can change between releases and is translated. The first two characters are the class: `23` is integrity constraint violation, `40` is transaction rollback, `42` is syntax error or access rule violation.

The code travels with other [error fields](https://www.postgresql.org/docs/current/protocol-error-fields.html): detail, hint, statement position, and the schema, table, column and constraint names when they apply. In psql, `\set VERBOSITY verbose` prints the code, and the `LAST_ERROR_SQLSTATE` variable holds it:

```text
=> \set VERBOSITY verbose
=> SELECT name FROM accounts;
ERROR:  42703: column "name" does not exist
LINE 1: SELECT name FROM accounts;
               ^
LOCATION:  errorMissingColumn, parse_relation.c:3716
=> \echo :LAST_ERROR_SQLSTATE
42703
```

In Python, psycopg exposes the same value as `e.sqlstate` and raises a subclass named after the condition, such as `UndefinedColumn` or `SerializationFailure`.

## What an MCP tool should hand back

The MCP tools specification separates protocol errors from tool execution errors. Execution errors, such as a failed query, come back as a normal tool result with `isError: true` ([MCP tools spec](https://modelcontextprotocol.io/specification/2025-06-18/server/tools)). A tool that only says "query failed" leaves the model guessing.

If you write or choose a Postgres MCP server, check that its error result keeps at least:

- `sqlstate`, unchanged
- the primary message, plus `detail` and `hint` when present
- the constraint, table or column name when Postgres supplied one
- a note on whether the transaction was rolled back

It should leave out connection strings and passwords. The model will copy whatever it sees into commits, PR descriptions and chat. The [Postgres MCP server safety checklist](/blog/postgres-mcp-server-safety-checklist/) covers the rest of that boundary.

## The routing table

Every code below was produced in a real run against PostgreSQL 17.12 using the script later in this post.

| SQLSTATE | Condition name | Lane | Next action |
| --- | --- | --- | --- |
| `40001` | serialization_failure | Retry | Rerun the whole transaction with backoff |
| `40P01` | deadlock_detected | Retry | Rerun the whole transaction, then fix lock order |
| `55P03` | lock_not_available | Retry later | Back off; find the session holding the lock |
| `57014` | query_canceled | Inspect | Timeout or cancel; fix the query before retrying |
| `57P01` | admin_shutdown | Connection | Reconnect, then rerun the transaction |
| none | (client-side failure) | Connection | Reconnect; check host, socket and credentials |
| `25P02` | in_failed_sql_transaction | Roll back | Find the first error in the transaction |
| `42601` | syntax_error | Fix SQL | Rewrite the statement |
| `42P01` | undefined_table | Fix SQL | Check the table name, schema and `search_path` |
| `42703` | undefined_column | Fix SQL | Check the schema, spelling and quoting |
| `22P02` | invalid_text_representation | Fix data | Fix the input value or the cast |
| `22012` | division_by_zero | Fix SQL | Guard the divisor |
| `23505` | unique_violation | Fix data | Change the input; retry only in the case below |
| `23503` | foreign_key_violation | Fix data | Insert the parent row first or fix the key |
| `23502` | not_null_violation | Fix data | Supply the value |
| `23514` | check_violation | Fix data | Respect the constraint |
| `25006` | read_only_sql_transaction | Stop | The caller tried to write on a read path |
| `42501` | insufficient_privilege | Stop | Do not look for a way around the permission |

## Retryable: 40001 and 40P01

PostgreSQL's [serialization failure handling](https://www.postgresql.org/docs/current/mvcc-serialization-failure-handling.html) page says applications at Repeatable Read or Serializable must be ready to retry `40001`, and that retrying `40P01` may also be advisable. It stresses retrying the complete transaction, including the logic that decided which SQL to send and which values to use. Replaying only the failed statement is wrong, because the rest of the transaction was rolled back with it.

The same page says `23505` and `23P01` are sometimes worth retrying, for example when two writers picked the same new key after reading the current keys. Treat that as an exception you opt into for specific code paths, not a default. An agent that retries every unique violation will spin on real duplicates.

A deadlock that keeps happening is a design bug. Retrying keeps the run alive; making both code paths take locks in the same order fixes it. The [deadlock and lock timeout guide](/blog/test-postgres-deadlocks-lock-timeouts/) and the [serialization retry guide](/blog/test-postgres-serialization-failure-retries/) go deeper on each.

## 55P03 and 57014 look alike but are not

Both can say "canceling statement due to...". The code tells you which.

`55P03` means the statement waited longer than `lock_timeout` for a lock another session holds. The SQL may be fine. Back off and retry, and if it repeats, look at `pg_stat_activity` and `pg_locks` for the blocker.

`57014` means the statement itself was canceled, either by `statement_timeout` or by an explicit cancel request. Retrying the same slow query usually times out again, so the agent should narrow the query, add an index or predicate, or report that the work is too large. The [query cancellation guide](/blog/test-postgres-statement-timeouts-query-cancellation/) separates server timeouts, client cancels and outer process deadlines.

## Connection failures may have no SQLSTATE

Class `08` (connection exception) and codes such as `57P01` cover connection loss the server knows about. In our runs, deleting a disposable copy while a session was open gave that session `57P01`, "terminating connection due to administrator command".

Failures the client detects on its own often carry no SQLSTATE. Connecting to a missing socket, a bad password, and a server that closed the connection unexpectedly all reached psycopg as `OperationalError` with `sqlstate` set to `None`. For the missing socket and the bad password, psql printed the message and exited with status 2. We did not see a class `08` code from either client in these tests. So the connection lane needs two checks: a class `08` or `57P0x` code, or an error with no code at all.

## 25P02 hides the real error

"current transaction is aborted, commands ignored until end of transaction block" means an earlier statement in the same transaction already failed. The agent or the tool swallowed that first error and kept going. Do not route on `25P02`. Roll back, then look for the first error, which is the one that matters.

## Fix the SQL: classes 42, 22 and 23

Syntax errors, missing relations and columns, bad casts and constraint violations are deterministic. Running the same statement again gives the same error. The useful next step is to read the schema (`\d accounts` in psql, or `information_schema.columns`), read the constraint name from the error, and change the SQL or the input.

`42501` and `25006` also sit in classes that look fixable, but they mean the caller tried something it is not allowed to do. An agent should report them, not hunt for a role or setting that makes them go away.

## Reproduce each error in a disposable copy

Error handling code is only trusted once each branch has run. Lock timeouts, deadlocks and serialization failures need two sessions and a known starting state, which is awkward on a shared database and easy on a private copy.

The [PGSandbox runner](https://github.com/LVTD-LLC/pgsandbox) is a single Python script for Linux. It builds a template cluster once, then each run gets its own copy of that cluster with its own `postgres` process listening only on a private Unix socket. The connecting role is `sandbox`, which owns the `postgres` database but is not a superuser.

Start with a small fixture, `schema.sql`:

```sql
CREATE TABLE accounts (
  id integer PRIMARY KEY,
  email text NOT NULL UNIQUE,
  balance integer NOT NULL CHECK (balance >= 0)
);
CREATE TABLE orders (
  id integer PRIMARY KEY,
  account_id integer NOT NULL REFERENCES accounts(id),
  total integer NOT NULL
);
INSERT INTO accounts VALUES (1, 'ada@example.test', 100), (2, 'lin@example.test', 50);
INSERT INTO orders VALUES (1, 1, 30);
```

Build the template once, then create a copy per run:

```bash
export PGBIN=/usr/lib/postgresql/17/bin
./pgsandbox build errors-v1 schema.sql          # once per template version

run=$(./pgsandbox create errors-v1 --ttl 900)  # JSON: id, url, expires
id=$(jq -r .id <<<"$run")
trap './pgsandbox delete "$id"' EXIT
export DATABASE_URL=$(jq -r .url <<<"$run")    # never log it

uv run --with 'psycopg[binary]' python repro_errors.py
```

`--ttl` is in seconds, from 1 to 10800 (the default is three hours). A timer deletes the run at its deadline even if the trap never fires. On a long-lived runner, also schedule `./pgsandbox reap` from cron to catch runs left behind by a reboot. A template name cannot be rebuilt, so when the fixture changes, build `errors-v2`. See the [runner guide](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md).

`repro_errors.py` holds a classifier and one trigger per error. The classifier is the part to copy into your own tooling:

```python
import os, threading, time
import psycopg

URL = os.environ["DATABASE_URL"]

def next_action(err):
    code = err.sqlstate
    if code is None:
        return "connection: reconnect, then rerun the whole transaction"
    if code in ("40001", "40P01"):
        return "retry: rerun the whole transaction with backoff"
    if code == "55P03":
        return "retry: back off, then check who holds the lock"
    if code == "57014":
        return "inspect: timeout or cancel; fix the query before retrying"
    if code.startswith("08") or code in ("57P01", "57P02", "57P03"):
        return "connection: reconnect, then rerun the whole transaction"
    if code == "25P02":
        return "rollback: find the first error in this transaction"
    if code in ("42501", "25006"):
        return "stop: needs a privilege or write access it should not get"
    if code[:2] in ("22", "23", "42"):
        return "fix: change the SQL or the data, do not retry as-is"
    return "stop: report to a human"

def check(label, fn):
    try:
        fn()
        print(f"{label:18} no error")
    except psycopg.Error as e:
        print(f"{label:18} {e.sqlstate}  {type(e).__name__:26} -> {next_action(e)}")

def sql(statement):
    def run():
        with psycopg.connect(URL) as c:
            c.execute(statement)
    return run

check("syntax", sql("SELEC 1"))
check("missing table", sql("SELECT * FROM acounts"))
check("missing column", sql("SELECT name FROM accounts"))
check("bad cast", sql("SELECT 'abc'::integer"))
check("divide by zero", sql("SELECT 1 / 0"))
check("unique", sql("INSERT INTO accounts VALUES (3, 'ada@example.test', 0)"))
check("foreign key", sql("INSERT INTO orders VALUES (2, 99, 10)"))
check("not null", sql("INSERT INTO accounts VALUES (4, NULL, 0)"))
check("check", sql("UPDATE accounts SET balance = -1 WHERE id = 2"))
check("read only", sql("SET TRANSACTION READ ONLY; UPDATE accounts SET balance = 0"))
check("privilege", lambda: psycopg.connect(URL, autocommit=True).execute("CREATE DATABASE other"))

def aborted():
    with psycopg.connect(URL) as c:
        try:
            c.execute("SELECT name FROM accounts")
        except psycopg.Error:
            pass  # swallowing the first error is the bug
        c.execute("SELECT 1")
check("aborted txn", aborted)

def statement_timeout():
    with psycopg.connect(URL) as c:
        c.execute("SET statement_timeout = '100ms'")
        c.execute("SELECT pg_sleep(2)")
check("statement timeout", statement_timeout)

def lock_timeout():
    holder = psycopg.connect(URL)
    holder.execute("SELECT * FROM accounts WHERE id = 1 FOR UPDATE")
    try:
        with psycopg.connect(URL) as c:
            c.execute("SET lock_timeout = '100ms'")
            c.execute("UPDATE accounts SET balance = balance + 1 WHERE id = 1")
    finally:
        holder.close()
check("lock timeout", lock_timeout)

def deadlock():
    a, b = psycopg.connect(URL), psycopg.connect(URL)
    a.execute("UPDATE accounts SET balance = balance + 1 WHERE id = 1")
    b.execute("UPDATE accounts SET balance = balance + 1 WHERE id = 2")
    failures = []
    def a_waits():
        try:
            a.execute("UPDATE accounts SET balance = balance + 1 WHERE id = 2")
        except psycopg.Error as e:
            failures.append(e)
    t = threading.Thread(target=a_waits)
    t.start()
    time.sleep(0.3)
    try:
        b.execute("UPDATE accounts SET balance = balance + 1 WHERE id = 1")
    except psycopg.Error as e:
        failures.append(e)
    t.join()
    a.close(); b.close()
    raise failures[0]
check("deadlock", deadlock)

def serialization():
    a, b = psycopg.connect(URL), psycopg.connect(URL)
    for c in (a, b):
        c.execute("SET TRANSACTION ISOLATION LEVEL SERIALIZABLE")
        c.execute("SELECT sum(balance) FROM accounts")
    a.execute("UPDATE accounts SET balance = balance + 10 WHERE id = 1")
    b.execute("UPDATE accounts SET balance = balance + 10 WHERE id = 2")
    a.commit()
    try:
        b.commit()
    finally:
        a.close(); b.close()
check("serialization", serialization)

def terminated():
    victim = psycopg.connect(URL, autocommit=True)
    with psycopg.connect(URL, autocommit=True) as c:
        c.execute("SELECT pg_terminate_backend(%s)", (victim.info.backend_pid,))
    time.sleep(0.2)
    victim.execute("SELECT 1")
check("terminated", terminated)

check("no server", lambda: psycopg.connect(
    "postgresql://sandbox@/postgres?host=/tmp/no-such-socket-dir"))
```

On a fresh copy it prints one line per case:

```text
syntax             42601  SyntaxError                -> fix: change the SQL or the data, do not retry as-is
missing table      42P01  UndefinedTable             -> fix: change the SQL or the data, do not retry as-is
missing column     42703  UndefinedColumn            -> fix: change the SQL or the data, do not retry as-is
bad cast           22P02  InvalidTextRepresentation  -> fix: change the SQL or the data, do not retry as-is
divide by zero     22012  DivisionByZero             -> fix: change the SQL or the data, do not retry as-is
unique             23505  UniqueViolation            -> fix: change the SQL or the data, do not retry as-is
foreign key        23503  ForeignKeyViolation        -> fix: change the SQL or the data, do not retry as-is
not null           23502  NotNullViolation           -> fix: change the SQL or the data, do not retry as-is
check              23514  CheckViolation             -> fix: change the SQL or the data, do not retry as-is
read only          25006  ReadOnlySqlTransaction     -> stop: needs a privilege or write access it should not get
privilege          42501  InsufficientPrivilege      -> stop: needs a privilege or write access it should not get
aborted txn        25P02  InFailedSqlTransaction     -> rollback: find the first error in this transaction
statement timeout  57014  QueryCanceled              -> inspect: timeout or cancel; fix the query before retrying
lock timeout       55P03  LockNotAvailable           -> retry: back off, then check who holds the lock
deadlock           40P01  DeadlockDetected           -> retry: rerun the whole transaction with backoff
serialization      40001  SerializationFailure       -> retry: rerun the whole transaction with backoff
terminated         57P01  AdminShutdown              -> connection: reconnect, then rerun the whole transaction
no server          None  OperationalError           -> connection: reconnect, then rerun the whole transaction
```

The copy is private, so nothing else touches the rows while the two-session cases run, and every run starts from the same template state. Which of the two deadlocked sessions Postgres cancels can vary. The code it reports does not.

`CREATE DATABASE` fails with `42501` here because `sandbox` cannot create databases. That is useful: it proves the agent's connection really is limited.

## Hosted option and limits

If you do not have a Linux runner, the hosted API at pgsandbox.dev (beta) offers the same copy-per-run model. Upload `schema.sql` as a template through the API, then run the script with the `./pg-cloud` wrapper from the same repo. The wrapper needs uv and a `PGSANDBOX_API_KEY` from [settings](https://pgsandbox.dev/settings). It provisions a database, sets `DATABASE_URL` and the libpq variables for the child command, and asks for deletion even if the command fails:

```bash
./pg-cloud --template errors-v1 --ttl 900 -- uv run --with 'psycopg[binary]' python repro_errors.py
```

We ran the script above on the runner, not on the hosted beta. Beta limits are 3 live databases and 5 stored templates per account, and running databases can be lost during maintenance. Retry HTTP 429 responses with backoff. See the [API docs](/docs/api).

Other limits to know:

- The runner is Linux only and meant for one trusted account running trusted code. It is not a multi-tenant boundary.
- Runner templates can enable `pgcrypto`, `citext`, `hstore` and `uuid-ossp`.
- Use synthetic data only, never production data or secrets.
- The hosted PGSandbox [MCP server](/docs/mcp) has a `run_sql` tool that returns PostgreSQL's error code, message, detail, hint and position when a statement fails. We did not test that path for this guide.

Tested on 2026-12-18 with PostgreSQL 17.12 through the open-source runner, psql 17 and psycopg 3. To set up the runner, follow the [runner guide](https://github.com/LVTD-LLC/pgsandbox/blob/main/RUNNER.md).

## FAQ

### Should an agent retry every Postgres error?

No. Retry `40001` and `40P01` by rerunning the whole transaction, and back off on `55P03`. Reconnect for connection failures. Everything in classes `42`, `22` and `23` will fail the same way again until the SQL or the data changes.

### Is 57014 retryable?

Only if you know the cause was outside the query, such as a deliberate cancel during shutdown. If `statement_timeout` fired, the same query will most likely time out again. Treat it as a signal to look at the query first.

### What if the MCP server does not return a SQLSTATE?

Then the agent can only guess from text, which the PostgreSQL docs advise against. Prefer a server that passes the code through. If you control the server, add the field: drivers already expose it, as `e.sqlstate` in psycopg and `LAST_ERROR_SQLSTATE` in psql.
