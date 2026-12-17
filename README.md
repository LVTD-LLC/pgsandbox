# PGSandbox

Build a PostgreSQL template once. Give each test run a fresh copy without replaying migrations.

This runner is for a **single trusted Linux account**. Use a disposable CI runner or a dedicated account. Never give untrusted tenants, code or SQL access to the operator account. The hosted control plane is separate.

Requires Python 3, GNU coreutils and PostgreSQL server tools. Run as a non-root user. Keep state on local storage. A filesystem with reflink support uses copy-on-write; other filesystems copy the entire cluster.

```sh
export PGBIN=/usr/lib/postgresql/17/bin
# Schedule cleanup before creating runs (use absolute paths in cron).
# * * * * * /opt/pgsandbox/pgsandbox reap
./pgsandbox build orders-v1 migrations/*.sql fixtures.sql --extension pgcrypto
run=$(./pgsandbox create orders-v1)
id=$(printf %s "$run" | jq -r .id)
trap './pgsandbox delete "$id"' EXIT
export DATABASE_URL=$(printf %s "$run" | jq -r .url)
# Keep the connection string out of logs.
npm test
```

The example uses jq. For application-managed migrations, export schema and synthetic fixtures as plain SQL first. Do not copy production secrets or identifiable customer records. Each input runs in a separate psql session. Use a new template name after changing migrations, seed data, extensions or server major version. Keep the selected binaries installed.

Runs have an independent cluster, a private Unix socket, a random SCRAM password and a non-superuser owner. No TCP listener. Expiration defaults to three hours; shorten with `--ttl SECONDS`. A detached timer stops each expired run and frees storage. Install the cron fallback as well for restarts or interrupted timers. Templates persist. For a custom PGSANDBOX_HOME, give cron the same absolute directory.

Run `bash tests/smoke` for the two-copy isolation and cleanup check. PostgreSQL articles are in [blog](blog).

## Use a dedicated remote worker

On a disposable Linux worker that only your trusted team uses, install the executable at `~/bin/pgsandbox` and build a template under that account with the default state directory. Set up a pinned host key and a dedicated SSH alias (here, `db-worker`) on your CI runner. OpenSSH must permit Unix socket forwarding. No public PostgreSQL port is required.

```sh
./pg-run --ttl 900 db-worker orders-v1 npm test
```

The child inherits a libpq-compatible DATABASE_URL through an owner-only local Unix socket. The wrapper closes the tunnel and requests deletion even when tests fail. The server timer covers abrupt disconnects. TTL limits database lifetime, not command runtime. Do not share worker SSH credentials with untrusted PRs or agents: they grant shell access. Run the wrapper from trusted CI, not a fork. This is self-hosting, not a shared tenant service.
