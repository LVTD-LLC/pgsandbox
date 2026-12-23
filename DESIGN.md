# Design

The visual and verbal language of PGSandbox, for anyone changing its interface.
The source of truth for values is the block of CSS variables at the top of
`app/assets/style.css`; this file explains how to use them.

## Voice

_Not written yet._ Describe the brand's personality and how interface copy
should sound. Until then: plain, direct and calm. Short sentences, everyday
words, no exclamation marks, no jargon on pages a customer reads.

## Product-specific direction

_Not written yet._ Add what is particular to this product: imagery, density,
illustration style, patterns to prefer or avoid.

## Colour

Always use the variables, never a literal colour. Both themes are first-class:
check every change in light and dark.

| Variable | Light | Dark | Use |
| --- | --- | --- | --- |
| `--accent` | `#007562` | `#5af2c2` | The brand colour: primary buttons, links in prose, focus rings, the logo |
| `--accent-fg` | chosen for contrast | chosen for contrast | Text on an accent background |
| `--accent-soft` | `#e4faf3` | `#103932` | Tinted background behind accent-coloured text: badges, alerts, the active navigation item |
| `--bg` | `#ffffff` | `#0c0a09` | Page background |
| `--bg-soft` | `#fafaf9` | `#141211` | Hover states, table headers, quiet panels |
| `--card` | `#ffffff` | `#141211` | Cards, inputs and buttons |
| `--fg` | `#1c1917` | `#f5f5f4` | Body text and headings |
| `--fg-muted` | `#78716c` | `#a8a29e` | Secondary text, hints, captions |
| `--border` | `#e7e5e4` | `#292524` | Dividers and card outlines |
| `--border-strong` | `#d6d3d1` | `#3f3a37` | Input and button outlines |

The accent is for the one thing on a screen that matters most. A page with
three accent-coloured buttons has no primary action.

Generated link-preview cards take their colours from `THEME` in
`app/src/og.rs`; keep its accent equal to the dark `--accent`.

## Brand assets

| File | Where it appears |
| --- | --- |
| `app/assets/logo.svg` | Inline beside the product name in the navigation bar. Square. `currentColor` follows the accent in both themes. |
| `app/assets/favicon.svg` | The browser tab and the top of the README |
| `app/assets/og-image.png` | The default link-preview image, 1200 × 630. Source: `app/og-image/build.cjs` |

## Type

- One family: `--font` (Inter, then the system sans-serif). Code uses `--mono`.
  No web fonts are loaded; do not add one without measuring its cost.
- Body text is 15px at line-height 1.55. Small print is 13px.
- Headings are tight (`line-height: 1.15`, slight negative tracking). Landing
  screen titles scale with the viewport: `clamp(40px, 8vw, 88px)`.
- Weight carries hierarchy: 500 for controls, 600 for headings. Avoid italics
  and underlines for emphasis.

## Space and shape

- Content sits in `.container`: at most 1040px wide with 20px side padding.
- Cards and panels use `--radius` (12px); buttons and inputs use 8px; pills use 999px.
- Buttons are 34px tall, 42px for the large call to action.
- Depth comes from borders, not shadows. `--shadow` is a hairline in light mode
  and nothing in dark mode.

## Layout patterns

- **Landing page:** one idea per full-height screen: a headline, one short
  supporting paragraph, and the same single call to action in the hero and the
  final screen. No grids of feature cards. Exactly one `h1`.
- **Forms:** one column, label above input, the error shown above the form
  with the person's input kept. A form posts to the address it was served from.
- **Signed-in pages:** a page title, then panels. Destructive actions sit last,
  in their own group, and ask for confirmation.
- **Tables:** only for genuinely tabular data, inside a horizontally scrollable wrapper.

## Components

Reuse the existing classes before writing new CSS: `.btn`, `.btn-primary`,
`.btn-lg`, `.form`, `.alert`, `.badge`, `.panel`, `.muted`, `.small`, `.lede`,
`.eyebrow`, `.prose` for rendered Markdown. A new component earns its place
when it is needed in a second spot.

## Accessibility

- Text meets WCAG AA contrast in both themes. Re-check when the accent changes.
- Every interactive element is reachable by keyboard and shows a visible focus
  ring (`outline: 2px solid var(--accent)`).
- Use real elements: `button` for actions, `a` for navigation, `label` for
  every input, one `h1` per page, headings in order.
- Decorative icons carry `aria-hidden="true"`; meaningful images carry alt text.
- The interface is almost still. If you add motion, honour `prefers-reduced-motion`,
  and never make motion the only way to learn something.
- Pages work without JavaScript. Scripts add convenience, not access.

## Avoid

- Literal colours, inline styles, and one-off spacing values.
- A CSS framework, icon font or component library.
- Modals for content that could be a page. Carousels. Auto-playing anything.
- Technical vocabulary on public pages: stack names, acronyms, internal terms.
- More than one primary action on a screen.
