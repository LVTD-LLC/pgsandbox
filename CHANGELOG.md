# Changelog

## 2026-12-17

- Add pg-cloud for one-command hosted test databases over an authenticated HTTPS tunnel.
- Run CI commands against dedicated remote workers over private SSH sockets.
- Automatically stop expired copies and release their storage, with scheduled cleanup as a fallback.
- Build reusable PostgreSQL snapshots from SQL and fixtures, clone per test run, and expire runs after three hours by default.
