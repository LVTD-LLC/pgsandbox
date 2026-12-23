# Design

The visual and verbal language of PGSandbox, for anyone changing its interface.
The source of truth for values is the block of CSS variables at the top of
`app/assets/style.css`; this file explains how to use them.

## The idea

PGSandbox sells one thing: a database that is real for a few minutes and then
gone. The interface should feel like a well-kept lab bench: paper-white
surfaces, ink-dark instrument panels, exact numbers, and one recurring signal,
the amber lifetime bar, wherever something is going to expire.

## Voice

Plain, exact and calm. Say what the service does and name the limit. Prefer a
number to an adjective ("deleted within three hours", not "ephemeral"). No
exclamation marks, no "simply", no claims the code does not enforce. Public
pages may use the product's own vocabulary where a developer would expect it
(template, database, MCP, API); avoid internal names (worker, cluster, tenant).

Copy rules for marketing pages:

- One primary action per page. While sign-up is by invitation it is
  "Request access", and it always leads to the waitlist.
- Every number on a public page is enforced by the service or stated in the
  docs. When a limit changes, change the page in the same commit.
- Do not describe a database as fast, cheap or secure. Describe what happens.

## Colour

Always use the variables, never a literal colour. Both themes are first-class:
check every change in light and dark.

| Variable | Light | Dark | Use |
| --- | --- | --- | --- |
| `--bg` | `#fbfbf8` | `#0a100e` | Page background (paper) |
| `--bg-soft` | `#f2f3ee` | `#111a17` | Sidebar, table headers, quiet panels |
| `--card` | `#ffffff` | `#0f1714` | Cards, inputs, secondary buttons |
| `--fg` | `#0c1512` | `#e8efeb` | Text; also the primary button in light mode |
| `--fg-muted` | `#57635d` | `#93a19a` | Secondary text, hints, captions |
| `--border`, `--border-strong` | `#e1e4dc`, `#c3c9bf` | `#1e2925`, `#34433d` | Dividers; input and card outlines |
| `--accent` | `#0a7a5e` | `#5af2c2` | Links, focus rings, eyebrows, success marks; the primary button in dark mode |
| `--accent-soft` | `#e2f5ec` | `#0f2f26` | Tint behind accent text: badges, notices |
| `--ink`, `--ink-fg`, `--ink-muted`, `--ink-line` | dark panel set | same | Terminal figures and code blocks, dark in both themes |
| `--mint` | `#5af2c2` | same | Highlights inside ink panels |
| `--amber`, `--amber-fill`, `--amber-soft` | `#a15c07`, `#f3c04b`, `#fdf3d7` | adjusted | Anything about expiry: lifetime bars, one-time secrets, full quotas |
| `--danger`, `--danger-soft` | `#b42318`, `#fdecea` | adjusted | Destructive buttons and error notices |

Amber means "this will not last". Do not use it for decoration. The accent is
for the thing on a screen that matters most; a page with three accent-coloured
buttons has no primary action.

Generated link-preview cards take their colours from `THEME` in
`app/src/og.rs`; keep its accent equal to `--mint`.

## Type

- **Schibsted Grotesk** (`--font`) for everything a person reads: headings at
  700–800 with tight tracking, body at 400, controls at 600.
- **JetBrains Mono** (`--mono`) for everything a machine would say: code,
  identifiers, figures, eyebrows, table headers and numbers that change.
- Both are self-hosted variable fonts in `app/assets/fonts/` (about 38 KB each,
  Latin subset, SIL Open Font License; the licence texts sit beside them). The
  layout preloads the sans face and declares both with hashed URLs. Do not add
  a third family.
- Body text is 15.5px at line-height 1.6. Landing headlines scale with the
  viewport (`clamp`), never below 40px on a phone.

## Layout

Two frames, chosen in `views::layout`:

- **Marketing frame** (signed-out pages, docs, blog, legal): a sticky header
  with the single call to action, a 1128px container and a four-column footer.
- **Product frame** (dashboard, templates, connect, settings, admin, billing
  when signed in): a sidebar with the product navigation and the account menu
  at its foot, and a workspace up to 1080px wide.

### Landing page

`views::pages::home()` runs in this order and each section makes one argument:
hero (what it is in one sentence, inline waitlist form, one terminal figure),
when you would use it (concrete situations), how it works (three numbered
steps, each with a figure), agents, pricing with the self-hosting option,
limits, questions, closing call to action. Keep exactly one `h1`. Section
headings are `h2`; step and item titles are `h3`. A heading should say what the
section is on its own: no label above it, no coloured or italic word inside it,
and numbers only where the reader follows a sequence.

When the headline changes, update `HOME_TITLE` and `SITE_DESCRIPTION` in
`views/mod.rs` to match and regenerate the default card.

### Figures

A `.fig` is a framed, captioned illustration of the product talking: a title
bar with a label and a status, then monospaced lines. Dark (`.fig`) for
terminal sessions, light (`.fig-light`) for requests, records and tables. A
figure shows something the product really returns; mark invented sample values
as samples by keeping them obviously generic (`orders-v3`, `7f3a9c2e`).

### Product pages

A page title with a one-line description and, where it applies, a quota
(`3 of 3 running`). Then cards: a list of what exists first, the form that
creates more second. A one-time secret appears in an amber `.secret` panel
directly under the title and nowhere else. Destructive actions are small,
outlined in the danger colour, and never the primary button.

## Components

Reuse the existing classes before writing new CSS: `.btn` (`-primary`, `-lg`,
`-sm`, `-block`, `-danger`), `.form`, `.form-row`, `.hint`, `.alert`, `.badge`
(`-amber`, `-quiet`), `.card` with `.card-head` and `.card-body`, `.rows`,
`.empty`, `.panel`, `.snippet`, `.guide`, `.quota`, `progress.life-bar`,
`.eyebrow`, `.fig`, `.prose` for rendered Markdown. A new component earns its
place when it is needed in a second spot.

## Accessibility

- Text meets WCAG AA contrast in both themes. Re-check when a colour changes.
- Every interactive element is reachable by keyboard and shows a visible focus
  ring (`outline: 2px solid var(--accent)`).
- Use real elements: `button` for actions, `a` for navigation, `label` for
  every input, `progress` for lifetimes, one `h1` per page, headings in order.
- Decorative icons and figure ornaments carry `aria-hidden="true"`; a figure
  carries an `aria-label` that says what it shows.
- The only motion is the hero's lifetime bar, and it stops under
  `prefers-reduced-motion`. Never make motion the only way to learn something.
- Pages work without JavaScript. Scripts add convenience, not access. Public
  pages also render as Markdown for agents; check that a new section still
  reads in order as plain text.

## Brand assets

The mark is a database inside a countdown ring that has started to run down:
every database here deletes itself. All assets are generated from one mark and
one palette by `app/og-image/build.cjs`; change the script and rerun it rather
than editing an output. Keep clear space equal to the thickness of the ring,
and never close the ring.

| File | Where it appears |
| --- | --- |
| `app/assets/logo.svg` | Inline beside the product name. Square. `currentColor` follows the accent in both themes. |
| `app/assets/favicon.svg` | The browser tab and the top of the README |
| `app/assets/og-image.png` | The default link-preview image, 1200 × 630 |
| `app/assets/kit/` | Downloadable logos, icons and social images, listed on `/media-kit`; `card-mark.png` is the corner mark on generated per-page cards |
| `app/og-image/fonts/` | The full typefaces the generator outlines text with (the site serves the subsets in `app/assets/fonts/`) |

## Avoid

- Literal colours, inline styles, and one-off spacing values.
- A CSS framework, icon font or component library.
- Modals for content that could be a page. Carousels. Auto-playing anything.
- Grids of identical feature cards, stock illustrations, gradient blobs.
- Decoration that would fit any product: labels above headings, dots or
  squares before labels, statistics shown large for effect, arrows on buttons.
- More than one primary action on a screen.
