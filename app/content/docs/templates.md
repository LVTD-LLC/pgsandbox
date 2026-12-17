+++
title = "PostgreSQL templates"
slug = "templates"
description = "Prepare a reproducible schema and test data for each code version."
section = "features"
order = 2
+++

## Build once

Pass plain SQL files in execution order. Each runs in a separate session. Use only trusted scripts. Never upload production credentials or personal data. Use synthetic values that reproduce relevant distributions and edge cases.

```bash
./pgsandbox build orders-v2 migrations/*.sql seed.sql --extension pgcrypto
```

Repeat the extension option to add citext, hstore or uuid-ossp. Install their server packages first. Use a new template name after changing a migration, extension, fixture or PostgreSQL major version. Copies start from a stopped cluster and use reflinks when supported.
