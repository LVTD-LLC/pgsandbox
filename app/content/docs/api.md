+++
title = "Account API"
slug = "api"
description = "Use a personal API key to check your account."
section = "developer-tools"
order = 5
+++

## Authenticate

Create a key in [Settings](/settings) and store it as a CI secret. Send it as a bearer token to `GET https://pgsandbox.dev/api/v1/me`. Revoke unused keys. See the [API reference](/api/v1/docs). Database creation is currently available only through the [local runner](/docs/getting-started).
