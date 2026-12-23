+++
title = "Self-hosting"
slug = "self-hosting"
description = "Install the runner on a dedicated Linux account."
section = "deployment"
order = 4
+++

## Requirements

Use a dedicated non-root Linux account with Python 3, GNU coreutils and PostgreSQL server tools. Set PGBIN to the server binary directory, for example `/usr/lib/postgresql/18/bin`. Versions 16, 17 and 18 are covered by CI. Use local storage and keep the server tools installed.

## Access boundary

The connection uses a private Unix socket, not a TCP port. Run your tests and trusted agent in the same environment. Separate untrusted jobs with disposable virtual machines. Do not expose the runner as a public service. See [cleanup](/docs/expiry).
