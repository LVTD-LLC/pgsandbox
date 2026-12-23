+++
title = "Database expiry"
slug = "expiry"
description = "Stop a database immediately or let its timer reclaim storage."
section = "features"
order = 3
+++

## Cleanup

The default lifetime is three hours. Use `./pgsandbox create orders-v1 --ttl 600` for ten minutes. Delete early with `./pgsandbox delete ID`. A timer removes each expired copy. Schedule `./pgsandbox reap` every minute as a fallback for interrupted timers. Templates persist.
