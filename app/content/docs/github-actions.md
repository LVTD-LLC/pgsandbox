+++
title = "GitHub Actions"
slug = "github-actions"
description = "Give every pull request its own Postgres database and a report of what its migrations changed."
section = "developer-tools"
order = 4
+++

## What it does

The [PGSandbox action](https://github.com/LVTD-LLC/pgsandbox-action) is one step you add to a workflow and then leave alone.

- On your default branch it runs your migrations and saves the result as a template.
- On a pull request it starts a copy of that template, applies only the migrations the pull request adds, and comments with the schema changes and anything risky in them.
- When a run fails, the database stays up until it expires, so you or your agent can look inside.

## Set it up

Create a key in [Settings](/settings) and save it as the repository secret `PGSANDBOX_API_KEY`. Then add a workflow:

```yaml
name: database
on:
  pull_request:
  push:
    branches: [main]

permissions:
  contents: read
  pull-requests: write
  actions: read

jobs:
  database:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v6
      - uses: LVTD-LLC/pgsandbox-action@v1
        with:
          api-key: ${{ secrets.PGSANDBOX_API_KEY }}
          migrate: python manage.py migrate --noinput
      - run: pytest
```

`migrate` is any shell command: `sqlx migrate run`, `bin/rails db:migrate`, `npx prisma migrate deploy`, `alembic upgrade head`. It and every later step get `DATABASE_URL` and the standard `PG*` variables. Add `seed` to insert synthetic rows the first time the template is built, and `test` to run tests inside the step.

## The report

The action compares the schema before and after `migrate` and posts one comment, updated on every push:

- Tables, columns, indexes, constraints, views, enums and functions that were added, dropped or changed.
- Warnings that use real row counts from the template: a dropped column or table that holds rows, a type change or new `NOT NULL` on a populated table, a constraint checked against existing rows, rows lost during the migration, a removed enum value.

The warnings are only as good as the data in the template. Seed it with rows shaped like production, never with production data.

## After a failure

When a command or a later step fails, the report ends with the database id and when it expires. An agent [connected over MCP](/docs/mcp) finds it with `list_sandboxes`, where it is labelled with the repository, pull request and job, and investigates with `get_schema` and `run_sql`. The next run for the same pull request deletes it.

## Security and limits

The API key is read by the action's step only. Later steps reach the database through a local tunnel that holds a [database token](/docs/api), which opens that one database and nothing else on the account. Pull requests from forks and Dependabot receive no secrets; the action skips them and sets its `skipped` output.

An account runs three databases at a time, so add a `concurrency` group if many pull requests run at once. Queries travel from the runner to our data centre, so a migration check or integration tests work well, while a suite of thousands of small queries is faster against a Postgres service container on the runner.

Inputs, outputs and more examples are in the [action's README](https://github.com/LVTD-LLC/pgsandbox-action#readme).
