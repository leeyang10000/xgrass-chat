# Xgrass overlay for UI/UX Pro Max

Mandatory when this skill is used to design, restyle, review, or implement an
**xgrass-chat app** (bundled built-ins and third-party apps alike). Catalog
search still informs hierarchy, density, motion, accessibility, and
anti-patterns. It does **not** choose colours, fonts, radii, or shadows for
an xgrass app.

Read this file before applying `--design-system` colours, Google Fonts, CDNs,
or generated tokens. Host appearance is the only source of truth.

## Host tokens (required)

Every app UI must follow the live host snapshot and keep following it while
open. Do not read `prefers-color-scheme` alone. Do not freeze theme, palette,
font size, or locale at first paint.

1. `GET .../host/settings`, then `EventSource` on `.../host/settings/events`.
2. Apply `theme` / `colorScheme`, `palette`, `fontSize`, and `locale` on every
   `settings` frame. When `theme` is `system`, also listen to
   `prefers-color-scheme`.
3. Style with the host canvas tokens from `ui/src/styles.css` (copied into
   built-in `theme.css`): `--bg`, `--bg-soft`, `--surface`, `--surface-strong`,
   `--text`, `--secondary`, `--tertiary`, `--caption`, `--border`,
   `--border-strong`, `--hover`, `--blue` (accent), `--blue-soft`,
   `--blue-border`, `--green`, `--red`, `--amber`, `--code-bg`, `--card-shadow`,
   `--focus-ring`, `--sans`, `--mono`. Switch with `html.dark` and
   `html[data-palette="warm|forest|ocean|dusk|graphite"]`. `neutral` has no
   palette attribute.
4. Use `var(--token)` in component CSS. No raw hex in app styles. Charts, SVG
   strokes, empty states, and error banners must follow the same tokens.
5. Re-render zh/en copy when `locale` changes.

Reference: built-in `theme.css` + `theme.js`. Edit `knowledge` then run
`node scripts/sync-builtin-theme.mjs`. Third-party apps may copy those two
files.

## Visual language (match the host canvas)

xgrass is a quiet desktop product, not a marketing landing page and not a
generic admin CRUD skin.

- **Surfaces:** page `--bg`; cards/lists `--surface`; toolbars a light
  `--bg-soft` wash (`color-mix(in srgb, var(--bg-soft) 45%, transparent)`).
- **Lines:** hairline `0.5px solid var(--border)` (controls use
  `--border-strong`). Do not use 1–2px chrome borders.
- **Radii:** 7–10px on buttons, inputs, tabs, list rows; 10–12px on cards;
  16–18px (`--radius`) only on large empty-state marks or dialogs; pills
  `999px` for chips and status.
- **Shadow:** `--card-shadow` only on hover/focus-within of a raised card.
  Selection uses background + border, never colour alone, never a heavy drop
  shadow.
- **Type:** host `--sans` / `--mono`. Body size tracks host `fontSize`
  (host 14px → ~13px app body). Title weight 600–650. No Google Fonts, no
  remote webfonts, no CDN scripts or images.
- **Controls:** compact 28px height on pointer; 44px min on coarse pointer
  and ≤640px. 110ms ease colour/background transitions. `cursor: pointer` on
  every clickable control. Visible `:focus-visible` via `--focus-ring`.
- **Primary action:** `--blue` fill, `--on-accent` (or white-equivalent token)
  label. Selected segmented controls and list rows: `--blue-soft` +
  `--blue-border`.
- **Icons:** inline SVG (currentColor), not emoji, not icon fonts. Icon-only
  buttons need an accessible name.
- **Empty states:** centred icon mark + title + one-line hint. No dashed
  placeholder boxes.
- **Tabs:** match host AppPane tabs — no boxed chrome, hover `--hover`,
  selected `--bg-soft` with inset `0.5px` hairline. Do not use a thick
  underline as the only selected cue.
- **Density:** internal tool (`--density` 7–8 if you run `--design-system`).
  Exclude blur-heavy, glass, neon, and “AI purple” styles.

## Search-script rules

Run `scripts/search.py` from **this skill directory** (or pass its absolute
path). Python 3 stdlib only; do not install packages.

Use `--design-system` for hierarchy, density, motion, and anti-patterns.
Ignore the generated hex palette, font pairing, and Google Fonts URL. Map
any “primary / surface / text / border” roles onto the host tokens above.

Useful queries for xgrass apps:

```text
python3 scripts/search.py "internal operations dashboard" --design-system --density 8 --motion 3 --variance 4
python3 scripts/search.py "keyboard focus modal" --domain ux
python3 scripts/search.py "error summary validation" --domain ux
python3 scripts/search.py "icon button accessible label" --domain icons
python3 scripts/search.py "chip badge overflow nowrap" --stack html-tailwind
```

Static xgrass app UI is HTML + CSS + vanilla JS (no Tailwind runtime, no
React in the iframe). Treat `--stack html-tailwind` as layout/a11y guidance
only; emit plain CSS against host tokens.

## Hard no

- Public CDNs, webfonts, remote scripts, remote images
- Parallel theme systems or hard-coded hex in component CSS
- `prefers-color-scheme` as the only dark-mode source
- Disabling zoom, hover-only actions, missing focus rings
- Mixing a generated landing-page style (glass, aurora, clay, brutalism)
  into the host canvas
