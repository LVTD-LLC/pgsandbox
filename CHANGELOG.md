# Changelog

## 2026-12-17

- Run CI commands against dedicated remote workers over private SSH sockets.
- Automatically stop expired copies and release their storage, with scheduled cleanup as a fallback.
- Build reusable PostgreSQL snapshots from SQL and fixtures, clone per test run, and expire runs after three hours by default.
