+++
title = "Welcome to PGSandbox"
slug = "welcome"
description = "Temporary PostgreSQL databases for coding agents and CI, built from your template and deleted within three hours."
section = "getting-started"
order = 0
+++

## What is PGSandbox?

PGSandbox starts a temporary PostgreSQL database for one test run or one agent task. You describe your schema and seed data once as a template. Every database you start from it begins identical, and each one deletes itself within three hours.

There are three ways to use it, and all three run the same operations:

- **From a coding agent.** [Connect an MCP client](/docs/mcp) and let the agent build templates and start databases.
- **From CI or a script.** [Use the API](/docs/api) with an API key, or the `pg-cloud` wrapper that sets `DATABASE_URL` for your test command.
- **By hand.** Use the dashboard after you sign in.

[Run your first test](/docs/getting-started), then read about [templates](/docs/templates) and [expiry](/docs/expiry).

Access is by invitation during the beta. [Join the waitlist](/waitlist) and we will reply personally.
