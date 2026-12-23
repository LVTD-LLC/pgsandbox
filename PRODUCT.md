# Product

What PGSandbox is, who it is for and what it has to do well. Read this before
deciding *what* to build or how to trade one thing off against another;
[AGENTS.md](AGENTS.md) covers *how* to build it.

A fast, server-rendered SaaS built in Rust.

> **For agents.** A section that still says *Not written yet* is unknown, not
> open for invention. Ask the owner, write their answer here, and only then
> build on it.

## Why it exists

Cloud and self-hosted disposable PostgreSQL.

## Who it serves

Developers, agents and CI jobs

## The problem

_Not written yet._ Describe the problem in the users' own words and what they
do about it today.

## Main workflows

Build versioned templates from migrations and sanitized fixtures. Clone per run with scoped access. Delete after three hours by default.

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
