+++
title = "Run your first test"
slug = "getting-started"
description = "Start a temporary database, run a command against it and let it clean up."
section = "getting-started"
order = 1
+++

## Before you start

You need an account (access is by [invitation](/waitlist) during the beta) and an API key from [Settings](/settings#api-keys). Store the key as `PGSANDBOX_API_KEY` in your shell or your CI secret store.

## Run a command against a fresh database

Download the `pg-cloud` wrapper from the [repository](https://github.com/LVTD-LLC/pgsandbox) and install [uv](https://docs.astral.sh/uv/), which runs it. Then:

```bash
export PGSANDBOX_API_KEY=sr_...
./pg-cloud -- psql -c 'select version()'
```

The wrapper starts a database, opens a private tunnel to it, sets `DATABASE_URL` and the standard libpq variables for your command, and asks for the database to be deleted when the command exits. Nothing listens on a public port.

## Start from your own schema

Build a template once from the SQL that creates your tables and test rows, then start every run from it:

```bash
jq -n --rawfile sql schema.sql '{name:"orders-v1",version:17,sql:$sql}' |
  curl -fsS https://pgsandbox.dev/api/v1/templates \
    -H "Authorization: Bearer $PGSANDBOX_API_KEY" \
    -H 'Content-Type: application/json' --data-binary @-
./pg-cloud --template orders-v1 -- npm test
```

You can also build templates and start databases in the dashboard, or let an [agent do it over MCP](/docs/mcp).

## Next

Read how [templates](/docs/templates) work, how [expiry](/docs/expiry) reclaims a database, and the full [API](/docs/api).
