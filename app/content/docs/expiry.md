+++
title = "Database expiry"
slug = "expiry"
description = "Every database deletes itself. Choose how long it lives, or delete it early."
section = "features"
order = 3
+++

## Every database has a deadline

When you start a database you choose its lifetime with `ttl_seconds`, anywhere from 1 second to 10800 (three hours). Three hours is the default and the maximum. At the deadline the database is stopped and deleted together with its storage and its password.

```bash
curl -fsS https://pgsandbox.dev/api/v1/sandboxes \
  -H "Authorization: Bearer $PGSANDBOX_API_KEY" \
  -H 'Content-Type: application/json' -d '{"template":"orders-v1","ttl_seconds":600}'
```

The response includes `expires_at` in Unix seconds. The dashboard shows the time left for each running database.

## Delete early

An account runs up to three databases at a time, so free a slot as soon as a run finishes:

```bash
curl -fsS -X DELETE https://pgsandbox.dev/api/v1/sandboxes/$ID \
  -H "Authorization: Bearer $PGSANDBOX_API_KEY"
```

The `pg-cloud` wrapper does this for you when your command exits, and agents have a `delete_sandbox` tool. If a job crashes before it cleans up, the deadline still reclaims the database.

## What is kept

Templates stay until you delete them. Nothing inside an expired database can be recovered, which is the point: the next run starts from the template again.
