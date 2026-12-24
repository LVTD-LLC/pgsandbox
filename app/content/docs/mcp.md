+++
title = "Connect an agent"
slug = "mcp"
description = "Give a coding agent tools to start, list and delete temporary Postgres databases over MCP."
section = "developer-tools"
order = 6
+++

## Connect

The MCP server is `https://pgsandbox.dev/mcp` (Streamable HTTP). Add it to your client and sign in when the browser opens. The client receives its own token; you never paste a key.

```bash
claude mcp add --transport http pgsandbox https://pgsandbox.dev/mcp
```

Clients that read a JSON configuration take the same address:

```json
{ "mcpServers": { "pgsandbox": { "url": "https://pgsandbox.dev/mcp" } } }
```

A client without OAuth support can send an API key from [Settings](/settings#api-keys) as `Authorization: Bearer sr_...` instead. Disconnect a client at any time under Connected apps in Settings.

## Tools

Each tool acts as the signed-in account and returns the same document as its [API](/docs/api) endpoint.

| Tool | What it does |
| --- | --- |
| `get_account` | Shows which account the connection acts as |
| `update_profile` | Changes the display name |
| `build_template` | Runs your schema and seed SQL once and saves the result under a name |
| `list_templates`, `delete_template` | Shows and removes saved templates |
| `create_sandbox` | Starts a database, empty or copied from a template, with a lifetime up to three hours |
| `run_sql` | Runs SQL in a running database and returns the rows, or PostgreSQL's error message |
| `get_schema` | Describes tables with row counts, columns, constraints, indexes, views, enums and functions |
| `save_template` | Saves a running database as a template, replacing one of the same name |
| `list_sandboxes`, `delete_sandbox` | Shows running databases with their labels and deletes one early |
| `list_api_keys`, `revoke_api_key` | Shows API keys by name and prefix and revokes one |
| `list_connected_apps`, `disconnect_app` | Shows OAuth connections and ends one |
| `list_waitlist`, `invite_waitlist_entry` | Admin accounts only |

## What an agent cannot do

No tool creates an API key, changes the email address, password, passkeys or two-factor settings, or deletes the account. Those stay in the browser, where they are confirmed with your password or passkey. A leaked token can give up access but cannot create more.

`create_sandbox` returns the database password and a token for that one database once. Tell your agent to keep both out of logs, commits and pull request comments. Use synthetic data only.

## Working in a database

An agent needs no connection setup: `run_sql` and `get_schema` take the database id and work straight away. That also covers a database a CI run kept after a failure. `list_sandboxes` shows it with the label the run gave it, and the agent can query it to find out what went wrong.

To connect a PostgreSQL client instead: a database has no public port. `create_sandbox` returns a `connect_path`; open it as a bearer-authenticated WebSocket and send PostgreSQL protocol bytes in binary frames, or let the `pg-cloud` wrapper from the [API guide](/docs/api) do that and hand your command a `DATABASE_URL`.
