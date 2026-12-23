+++
title = "Run your first test"
slug = "getting-started"
description = "Start two independent databases on a Linux runner."
section = "getting-started"
order = 1
+++

## Install

Download the [runner](https://github.com/LVTD-LLC/pgsandbox) and follow [self-hosting](/docs/self-hosting). Run these commands from its directory as an unprivileged user. The example uses jq.

```bash
set -euo pipefail
echo 'CREATE TABLE orders(id integer); INSERT INTO orders VALUES (42);' > orders.sql
./pgsandbox build orders-v1 orders.sql
run=$(./pgsandbox create orders-v1)
id=$(jq -r .id <<<"$run")
trap './pgsandbox delete "$id"' EXIT
export DATABASE_URL=$(jq -r .url <<<"$run")
psql "$DATABASE_URL" -c 'SELECT * FROM orders'
```

Expect one row with ID 42. Do not log the URL. Repeat from the create step for a new copy.

## Hosted account

[Sign up](/sign-up) and verify your email, then [sign in](/sign-in) to view your [dashboard](/dashboard). Local databases do not need an account.
