+++
title = "PostgreSQL templates"
slug = "templates"
description = "Describe your schema and seed data once, then start every database from an identical copy."
section = "features"
order = 2
+++

## What a template is

A template is the result of running your SQL once in an empty PostgreSQL server, any major version from 13 to 18. It is saved under a name on your account. Each database you start from it begins with exactly that schema and those rows, so one run can never see what another left behind.

## Build one

Send plain SQL: the statements that create your tables and insert test rows. Use the dashboard, the `build_template` [MCP tool](/docs/mcp), or the API:

```bash
jq -n --rawfile sql schema.sql '{name:"orders-v2",version:17,extensions:["pgcrypto"],sql:$sql}' |
  curl -fsS https://pgsandbox.dev/api/v1/templates \
    -H "Authorization: Bearer $PGSANDBOX_API_KEY" \
    -H 'Content-Type: application/json' --data-binary @-
```

The SQL runs as one batch with a 12 second limit and the request must fit in 1 MiB. psql backslash commands are not interpreted. If the SQL fails, nothing is saved.

## Save a running database

When your schema comes from a migration tool rather than a SQL file, start an empty database, run the migrations and seed scripts against it, then save it with the `save_template` [MCP tool](/docs/mcp) or the API:

```bash
curl -fsS https://pgsandbox.dev/api/v1/sandboxes/$ID/template \
  -H "Authorization: Bearer $PGSANDBOX_API_KEY" \
  -H 'Content-Type: application/json' -d '{"name":"shop-main"}'
```

Saving under an existing name replaces that template, so one name such as `shop-main` can follow your main branch. Databases already started from the old copy are not affected.

## Rules that keep runs reproducible

- **Building from SQL needs a new name.** After you edit the SQL, an extension or the PostgreSQL version, build under a new name such as `orders-v3` and delete the old one when nothing uses it. Only saving a running database replaces a template in place.
- **Use synthetic data.** Never upload production rows, credentials or personal data. Generate values that have the shape and edge cases your tests need; [this guide](/blog/generate-test-data-postgres) has a tested script.
- **Extensions are chosen at build time.** Supported: pgcrypto, uuid-ossp, hstore, citext, pg_trgm and btree_gist. A database started from a template brings the template's version and extensions.

An account keeps up to five templates. Deleting a template does not affect databases already started from it.
