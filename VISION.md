# Vision

The long-term direction for PGSandbox: what it is becoming, what it will not
become, and the taste that should survive any single feature. Specifications
change every week; this file should change a few times a year.

> **For agents.** Use this to settle a close call, not to invent a roadmap.
> When a request conflicts with a non-goal or a principle below, say so before
> building. Sections marked *Not written yet* are the owner's to fill in.

## Direction

Multiple PostgreSQL majors and extension profiles first. Other engines later.

## Non-goals

No raw production data ingestion or arbitrary code on the control plane.

## Principles

_Not written yet._ Add the product's own principles above the engineering ones
below: the trade-offs the owner always makes the same way.

## Engineering principles that should not drift

These come with the codebase and have earned their place. Changing one is a
decision for the owner, not a side effect of a feature.

1. **Fast by construction.** Work is done once at build time or startup rather
   than on every request. A page should not get slower because a feature shipped.
2. **Boring to operate.** One binary and one Postgres database. A new moving
   part (a cache, a queue, a second service) needs a reason that outweighs
   running it forever.
3. **Checked before it runs.** SQL and HTML are verified at compile time, and
   behaviour is covered by tests against a real database. Prefer a design the
   compiler can check to one that needs a reviewer to notice.
4. **Small dependency surface.** Every dependency is a long-term cost. Use the
   standard library or a crate already in the tree before adding one.
5. **Private by default.** Collect what the product needs and nothing more.
   Secrets, codes and tokens are never logged.
6. **Plain language for people.** Public pages speak to customers in everyday
   words. Internal vocabulary stays in the code.

## Related

- [PRODUCT.md](PRODUCT.md): who the product serves today
- [TECH.md](TECH.md): the constraints these principles turn into
