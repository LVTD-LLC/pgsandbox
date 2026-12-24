+++
title = "API"
slug = "api"
description = "Start, list and delete temporary Postgres databases from CI jobs and scripts."
section = "developer-tools"
order = 5
+++

## Authenticate

Create a key in [Settings](/settings) and store it as a CI secret. Send it as a bearer token to `GET https://pgsandbox.dev/api/v1/me`. Revoke unused keys. See the [API reference](/api/v1/docs).

## Run a test

Install uv and download the `pg-cloud` wrapper from the [repository](https://github.com/LVTD-LLC/pgsandbox). Set PGSANDBOX_API_KEY in your CI secret store, then:

```bash
./pg-cloud -- psql -c 'select version()'
```

The wrapper provisions a database, sets DATABASE_URL and standard libpq variables for your command, then requests deletion. It bridges a private loopback port to the worker using an authenticated WebSocket over HTTPS. Keep the wrapper running while your command uses the database. No public database port or SSH key is needed.

## Reuse a template

Submit plain SQL, not psql commands or customer data. A template is private to your account. Use a new name for each version.

```bash
jq -n --rawfile sql fixtures.sql '{name:"orders-v1",version:17,extensions:["pgcrypto"],sql:$sql}' |
  curl -fsS https://pgsandbox.dev/api/v1/templates \
    -H "Authorization: Bearer $PGSANDBOX_API_KEY" \
    -H 'Content-Type: application/json' --data-binary @-
./pg-cloud --template orders-v1 -- npm test
```

## API contract

Send JSON to POST /api/v1/sandboxes. Use an empty object for PostgreSQL 16, specify a version from 13 to 18 and an extensions array, or specify a template name in the template field. Set ttl_seconds from 1 to 10800 (default 10800). An optional label (up to 80 characters) is shown in listings, for example the pull request the database serves. The response contains id, expires_at (Unix seconds), version, user, database, a one-time password, a one-time token and connect_path. Never log the response. Connect with a bearer-authenticated WebSocket at that path and send raw PostgreSQL bytes in binary frames, using SCRAM authentication inside the encrypted tunnel. The database role may create further databases in its own server, which test runners such as Django's and sqlx's need.

GET /api/v1/sandboxes and GET /api/v1/templates list your resources, and GET /api/v1/sandboxes/{id} returns one database. DELETE /api/v1/sandboxes/{id} and DELETE /api/v1/templates/{name} remove them. Names start with a lowercase letter followed by lowercase letters, digits, underscores or hyphens, up to 48 characters.

## Work in a database without a connection

POST /api/v1/sandboxes/{id}/sql with `{"sql": "..."}` runs one or more statements and returns the last one's result: status, columns and rows, with every value as PostgreSQL text or null. At most 1000 rows and about 256 KB come back; `truncated` says when more existed. Statements have 12 seconds. A failing statement returns HTTP 422 with PostgreSQL's error code, message, detail, hint and position.

```bash
curl -fsS https://pgsandbox.dev/api/v1/sandboxes/$ID/sql \
  -H "Authorization: Bearer $PGSANDBOX_API_KEY" \
  -H 'Content-Type: application/json' \
  -d '{"sql":"select count(*) from orders"}'
```

GET /api/v1/sandboxes/{id}/schema describes the database as one sorted JSON document: tables with exact row counts, columns, constraints, indexes and triggers, plus views, enums, functions and extensions. Fetch it before and after a migration and compare the two to see what the migration changed.

POST /api/v1/sandboxes/{id}/template with `{"name": "shop-main"}` saves the database as it is now as a template, replacing one of the same name. Run migrations and seed scripts with your own tools, save once, and start every later database from the result. Connections open at that moment are dropped while the database restarts.

## Database tokens

The token returned when a database starts is a credential for that database alone. It works as the bearer token for the database's connect, sql and schema endpoints and for deleting it, and stops working when the database expires. It cannot list or start databases, read or save templates, or reach the account. Hand it to the process that runs your tests instead of the API key, so code under test never holds a key to the whole account.

## Account endpoints

PATCH /api/v1/me changes the display name. GET /api/v1/keys lists API keys by name and prefix and DELETE /api/v1/keys/{id} revokes one. GET /api/v1/apps lists applications connected through OAuth and DELETE /api/v1/apps/{id} disconnects one. Creating keys and changing the email address, password, passkeys or two-factor settings happen only in the browser.

Admin accounts can read GET /api/v1/admin/waitlist and send an invitation with POST /api/v1/admin/waitlist/{id}/invite. Every endpoint except the WebSocket connection has an [MCP tool](/docs/mcp) that returns the same document.

## Beta limits

Three live databases and five stored templates per account. Requests must fit in 1 MiB. Supported extensions: pgcrypto, uuid-ossp, hstore, citext, pg_trgm and btree_gist. A cluster has 320 MiB of temporary storage including Postgres itself. Templates persist until deleted. Running databases are disposable and may be lost on maintenance. Retry HTTP 429 with backoff or free capacity. Use synthetic data only.
