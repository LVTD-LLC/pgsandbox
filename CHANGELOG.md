# Changelog

## 2027-01-02 — PGlite guide

- Rewrite the embedded Postgres and PGlite comparison as a tested guide: 12 concurrency and session checks on both, four PGlite surprises, and one test file that runs on either. The URL is unchanged. Update the links to it in two related posts.

## 2027-01-02 — Section links

- Give every blog and docs heading an id, made the way GitHub makes them, so links to a section work. 17 posts had links that did nothing.
- Correct five section links that pointed at headings that do not exist. A test now fails when a blog or docs page links to a missing section.

## 2027-01-01 — Copyright year

- Show the current year automatically in the site footer.

## 2027-01-01

- Rewrite the Testcontainers comparison as a tested guide to running Postgres tests without Docker: five options with working examples, what each leaves running when a test is killed, and a script that clears leftovers. The URL is unchanged.
- Remove the site-wide blog banner about an earlier command-line tool. The posts that use it already carry their own note.
- Delete four empty files left in the blog folder.

## 2026-12-31

- Rewrite the Postgres test database post as a tested guide: set up the login, locale and settings to match production, compare the two databases with one query, and stop a reset that points at the wrong database. Link it from three related posts. Correct the number of differences in its description.

## 2026-12-30

- Keep words whole in blog, docs and legal tables on phones; a table that is too wide scrolls inside its own box.
- Name every cookie on the privacy page: short-lived ones for an invitation, email confirmation, a sign-in code and connecting an app, and the one-year PostHog analytics cookie.
- Add ephemeral databases to the database sandbox post: two tested scripts that create and delete a temporary database or server, what `DROP DATABASE` leaves behind or refuses to drop, and a cleanup query for interrupted runs.
- Point internal links in blog posts at final addresses instead of redirects.

## 2026-12-29

- Rewrite the database branching post as a tested guide: what a new branch contains on five providers, five pairs of migrations run together in both orders, PostgreSQL 18's `file_copy_method = clone`, and a script that keeps one local database per Git branch. Link it from three related posts.
- Say on the privacy page what an access request stores, who receives it and how long it is kept, and that the bot check also runs on the waitlist form.

## 2026-12-28

- Publish a guide to generating realistic Postgres test data with plain SQL: a repeatable seed script for four related tables, a slow query that evenly random data hides, five common mistakes and a check that stops a bad load. Link it from two related posts and the templates docs.
- Count access requests from visitors who are not signed in: the waitlist confirmation page now sends `waitlist joined` from the browser, with no email or note. The server sent it for signed-in accounts only, so ordinary requests were missing from analytics. Document the event in ANALYTICS.md.

## 2026-12-27

- Rewrite the per-sandbox Postgres roles post as a tested guide to creating a user and database limited to that database: what `GRANT ALL PRIVILEGES ON DATABASE` leaves out, why revoking `CONNECT` from one user does nothing, and how to remove the login. Link it from three related posts.

## 2026-12-26

- Rewrite the Postgres MCP server security checklist: a tested query that lists what an agent's login can change, read and reach, the gaps left by the usual read-only user, and how to close them. Link it from the server comparison.

## 2026-12-25

- Rewrite the guide to choosing a Postgres MCP server: five servers tested with the same risky queries, picks by job, and a tested read-only database role.
- Correct six blog posts that said the MCP server cannot run SQL.

## 2026-12-24

- Document the GitHub Action (LVTD-LLC/pgsandbox-action): one workflow step gives each pull request a database copied from the main branch's template, applies its migrations, comments with the schema changes and warnings, and keeps the database for inspection after a failure.
- Let agents and scripts work in a database without a connection: `POST /api/v1/sandboxes/{id}/sql` and the `run_sql` MCP tool run SQL and return rows or PostgreSQL's own error message; `GET /api/v1/sandboxes/{id}/schema` and `get_schema` describe tables with row counts, columns, constraints, indexes, views, enums and functions as one comparable document.
- Save a running database as a template with `POST /api/v1/sandboxes/{id}/template` or the `save_template` MCP tool, replacing a template of the same name, so schemas built by migration tools can be reused.
- Return a token for each new database that reaches only that database (connect, SQL, schema, delete) and expires with it, so test processes need not hold the account API key.
- Add an optional label to databases, shown in listings and `GET /api/v1/sandboxes/{id}`.
- Let the database role create further databases inside its own server, which Django's and sqlx's test runners require.
- Correct 45 blog posts after the hosted relaunch: runner links now open the runner guide, the MCP server is described with its database tools, and supported PostgreSQL versions read 13 to 18.
- Rewrite the template database guide: what a copy includes and leaves out, the open-connections error, updating a template, and when to copy a whole cluster.

## 2026-12-23

- Fix the waitlist bot check not appearing after typing: the widget is now drawn as soon as Cloudflare's script loads.
- Support PostgreSQL 13, 14 and 15 alongside 16 to 18 in the hosted worker, the API, the MCP tools, the dashboard and the runner's CI checks. The worker now sets SCRAM password hashing explicitly, which PostgreSQL 13 needs.
- Simplify the landing page: a plainer headline, six concrete situations where a throwaway database helps, pricing (7-day free trial, then $9.99 a month), and a note that the code is MIT licensed and can be self-hosted. Remove decorative labels and the statistics strip.
- Show the Cloudflare check on the waitlist forms only after someone starts typing, and load its script only then.
- Add a copyable setup prompt to the Connect page so an agent can configure the MCP server and build a first template by itself.
- Replace the brand mark with a database inside a countdown ring and regenerate everything from it: inline logo, favicon, app icons, logos for light and dark, link-preview and social images, per-page cards and the downloadable media kit. The media kit page now lists the colours and typefaces.
- Redesign the whole site around the hosted product: a new design system (paper and ink surfaces, Schibsted Grotesk and JetBrains Mono, an amber lifetime bar for anything that expires), a rewritten landing page with an inline waitlist form, and a sidebar frame for signed-in pages.
- Add the product pages: Databases (start, watch time left, delete, one-time password), Templates (build from SQL, delete) and Connect (MCP, API key and CLI setup). They run the same operations as the API and MCP tools.
- Rewrite the docs for the hosted service and retire the self-hosting guide (old links redirect). The contact address is now rasul@pgsandbox.dev.
- Give agents the whole product over MCP: tools to build templates, start, list and delete databases, rename the account, list and revoke API keys, list and disconnect OAuth apps, and (for admins) read the waitlist and send invitations. Each tool shares its implementation with a JSON API endpoint; new endpoints cover the profile name, keys, connected apps and the waitlist. Neither door can create keys or change sign-in settings.
- Replace open sign-up with a waitlist: /waitlist stores each request, emails the owner with the applicant as Reply-To and posts the same notice through Apprise. Admins send invitations from /admin; an invitation link creates the account for the invited address only. `SIGNUP_MODE=open` restores open sign-up.
- Bind the main deploy job directly to the production environment and check credentials before building.
- Combine the runner, hosted CLI, worker and web application. Require PostgreSQL 16–18 runner checks before deployment.

- Rewrite the database migration testing guide for the current runner: eight migrations tested on empty and populated tables, a tested check script, locks and the Prisma shadow database.
- Correct the template database guide: copying a template needs no open connections under either copy strategy.

## 2026-12-22

- Publish a guide to resetting a Postgres database between tests, with measured timings, a leftover-state check and a tested reset function.
- Rewrite the PostgreSQL extensions guide for the current runner: trusted and superuser-only extensions, permission errors and a tested proof script.

## 2026-12-18

- Redirect the earlier site's /docs/, docs pages and /changelog to their current equivalents instead of returning 404.

## 2026-12-17

- Enable Sentry errors and sampled traces, plus PostHog pageviews and product events including successful sandbox creates.
- Count successful hosted database creates by UTC day without storing user or sandbox identifiers.
- Launch the elephant logo, downloadable media kit, app icons and branded social previews.
- Provision disposable Postgres clusters from account-owned snapshots over the authenticated API and tunnel connections over HTTPS.
- Omit embedded site metadata from article bodies; the app generates structured data.
- Isolate the cold password verification test from concurrent login tests.
- Publish runner and account guides.
- Set up verified accounts, PostgreSQL guides and CI-gated Kamal delivery for PGSandbox.
