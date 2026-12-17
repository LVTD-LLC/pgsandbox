# Analytics

The measurement contract for PGSandbox: what is measured, how events are named
and what is never collected. Change this file in the same commit as the code
that changes what is recorded.

## What we measure and why

_Not written yet._ Name the outcomes that matter, the funnel from first visit
to value, and the one north-star metric. Until then, the default funnel is:
visit → sign-up started → account verified → first signed-in session → returning.

## Sources of truth

| Question | Answer comes from |
| --- | --- |
| How many accounts, and when they were created | The `users` table in Postgres |
| What the server did | Structured logs (`tracing`), on standard output |

The database is always right about money and accounts. Analytics tools answer
questions about behaviour; never use them to decide what someone has access to.

No product analytics provider is built into this project. Server logs and the
database are the only records. Before adding a provider, write its events and
privacy rules into this file.

## Events

_No product-specific events yet._ List each one here when it is added: its
name, when it fires and its properties.

### Naming rules

- Event names are lowercase, in plain words: an object and a past-tense verb
  (`invoice sent`, `project created`). No prefixes, no camelCase.
- Property names are `snake_case`. Values are identifiers, enumerations,
  counts or booleans, never free text a person typed into a form.
- An event means the thing *succeeded*. Record it after the transaction
  commits, on the server, not when a button is clicked.
- Names are permanent. To change what an event means, add a new event and
  stop sending the old one; never repurpose a name.
- The person is the account id. Never use an email address as an identifier.

## Never collected

- Passwords, verification codes, recovery codes, session tokens, API keys or OAuth tokens
- Free-text form input in event properties
- Email addresses as event properties or identifiers
- Request bodies, cookies or authorization headers in logs or error reports

## Privacy and consent

- The Privacy page (`app/src/views/legal.rs`) lists every third-party service
  per enabled feature. Adding a provider means updating that page in the same change.
- Analytics is first-party: no advertising pixels and no data sold or shared for advertising.
- If you operate where consent is required before analytics cookies, add the
  consent step before enabling browser analytics there. The starter does not
  ship a consent banner.
- Deleting an account removes its rows from the database. Data already sent to
  a provider follows that provider's retention settings; set them deliberately.

## Changing what is measured

1. Add or change the event in code and in the table above, together.
2. Cover it with a test: the telemetry tests use a local collector and assert
   both what is sent and what is absent.
3. Check that no property carries anything from "Never collected".
4. Verify once against the real provider with a test account before relying on it.

## Hosted database usage

Count successful hosted sandbox creates by UTC day after the worker returns credentials. Includes clones and smoke runs, not template builds, rejected requests or self-hosted runs. Store no identifiers or payloads. Reporting is best effort: a database write failure logs a warning rather than withholding credentials.
