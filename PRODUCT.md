# Product

What PGSandbox is, who it is for and what it has to do well. Read this before
deciding *what* to build or how to trade one thing off against another;
[AGENTS.md](AGENTS.md) covers *how* to build it.

A fast, server-rendered SaaS built in Rust.

> **For agents.** A section that still says *Not written yet* is unknown, not
> open for invention. Ask the owner, write their answer here, and only then
> build on it.

## Why it exists

Hosted, temporary PostgreSQL databases for coding agents and CI. Each database starts from the customer's template and deletes itself within three hours.

## Who it serves

Developers who run tests in CI and developers who let coding agents write and run SQL. Agents themselves are users too: they reach the product over MCP.

## The problem

_Not written yet._ Describe the problem in the users' own words and what they
do about it today.

## Main workflows

Build a named template from schema and synthetic seed SQL. Start one database per test run or agent task from it, through the dashboard, the JSON API or an MCP tool. Delete it when the run ends; it deletes itself after at most three hours. Work in a database without a connection by running SQL and reading its schema over the API or MCP. Save a migrated database as a template, replacing the previous copy, so the next run starts where this one finished. In GitHub Actions the pgsandbox-action step does all of this and reports what a pull request's migrations changed.

## What good looks like

Measure time to first successful connection and verify cleanup.

## Scope

_Not written yet._ Say what is in scope now and, just as usefully, what is
deliberately out of scope.

## What every visitor already gets

These hold whatever the product becomes, because the starting point provides them:

- Pages render on the server and arrive complete. Nothing waits on JavaScript.
- A visitor can read every public page in light or dark mode, on any screen size.
- Access is by invitation: a visitor joins the waitlist, the owner replies personally and sends an
  invitation. Signing up from it takes a password and a six-character code.
- A signed-in person can manage their own account without contacting anyone:
  profile, password, passkeys, two-factor and deletion.
- Public pages carry a search description and a link-preview image.

## Related

- [VISION.md](VISION.md): where the product is heading and what it should never become
- [DESIGN.md](DESIGN.md): how it should look and sound
- [ANALYTICS.md](ANALYTICS.md): how success is measured
