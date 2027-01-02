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
open. Do not read `prefers-color-scheme` alone. Do not freeze theme, font size,
or locale at first paint.

1. `GET .../host/settings`, then `EventSource` on `.../host/settings/events`.
2. Apply `theme` / `colorScheme`, `palette`, `fontSize`, and `locale` on every
   `settings` frame. When `theme` is `system`, also listen to
   `prefers-color-scheme`. A new host defaults to `theme=dark` and
   `palette=neutral`. The host palette is live: `neutral` is the Orca
   default (no `data-palette` attribute), and `warm`, `forest`, `ocean`, `dusk`,
   `graphite` apply via `html[data-palette="<id>"]`. Remove the attribute when
   the palette is `neutral`. Do not add your own palette picker; users choose
   the host palette in Settings.
3. Style with the host canvas tokens from `ui/src/styles.css` (copied into
   built-in `theme.css`): `--bg`, `--bg-soft`, `--surface`, `--surface-strong`,
   `--text`, `--secondary`, `--tertiary`, `--caption`, `--border`,
   `--border-strong`, `--hover`, `--primary`, `--primary-foreground`,
   `--blue` (links, selection, unread), `--blue-soft`, `--blue-border`,
   `--green`, `--red`, `--amber`, `--code-bg`, `--card-shadow`,
   `--focus-ring`, `--sans`, `--mono`. Switch light/dark with `html.dark` and
   follow the host palette with `html[data-palette="..."]`. Palette overlays
   only tint the canvas and `--blue` tokens; `--primary` /
   `--primary-foreground` stay Orca so filled buttons keep high contrast.
4. Use `var(--token)` in component CSS. No raw hex in app styles. Charts, SVG
   strokes, empty states, and error banners must follow the same tokens.
5. Re-render zh/en copy when `locale` changes, with no reload. Every
   user-visible string inside the app (chrome, empty/error/toasts, menus,
   placeholders, `aria-label`) needs both dictionaries. Host `locale` from
   `/host/settings` + SSE is the source of truth after first paint; do not
   freeze `navigator.language`. `app.json` `i18n` only localizes Launchpad
   name/description. See `app-development` "Follow the host locale".

Reference: built-in `theme.css` + `theme.js`. Edit `knowledge` then run
`node scripts/sync-builtin-theme.mjs`. The script also copies the bundled Geist
font and its OFL from `ui/src/assets/fonts/` into every app's `ui/` directory.
Third-party apps copying the theme should include both local font files or
remove the `@font-face` declaration to use the system fallback.

## Visual language (match the host canvas)

xgrass uses the Orca 1.4 default light/dark visual language on its own layout:
a quiet desktop product, not a marketing landing page and not a generic admin
CRUD skin. Monochrome chrome carries the interface; saturated colour is
reserved for state (links, unread, success, warning, error, diffs).

- **Surfaces:** page `--bg`; cards/lists `--surface`; raised/selected controls
  `--surface-strong` / `--hover`. Toolbars a light
  `--bg-soft` wash (`color-mix(in srgb, var(--bg-soft) 45%, transparent)`).
- **Lines:** hairline `0.5px solid var(--border)` on chrome; `1px` on controls
  and inputs (`--border` / `--border-strong`). Do not use 1–2px chrome borders.
- **Radii:** `--r-sm: 6px`, `--r-md: 8px`, `--r-lg: 10px` (`--radius: 10px`);
  buttons, inputs, tabs, list rows 8px; cards and code blocks 10px; setting
  groups 12px; pills `999px` for chips and status; checkboxes/inline code 4px.
- **Shadow:** `--card-shadow` is `none` by default; only hover/focus-within
  uses `0 1px 2px rgb(0 0 0 / 0.04)`. Floating menus use `--menu-shadow` at
  radius 12px with 6px padding; dialogs use `--dialog-shadow`. Selection uses
  background + inset hairline, never colour alone, never a heavy drop shadow.
- **Type:** host `--sans` (locally bundled Geist for chrome; system UI for
  chat body) and `--mono`. Body size follows host `fontSize` (host default 13px
  renders at 13px app body; `--fs-sm` steps chrome down 1px). Title weight
  600; body 400; strong emphasis 700. No Google Fonts, no remote webfonts, no
  CDN scripts or images.
- **Controls:** compact 28px height on pointer; 44px min on coarse pointer
  and ≤640px. 150ms ease colour/background transitions (`prefers-reduced-motion`
  collapses to ~0ms). `cursor: pointer` on every clickable control. Visible
  `:focus-visible` via `--focus-ring` (neutral 3px ring + `--ring`).
- **Primary action:** `--primary` fill (near-black in light, near-white in
  dark) with `--primary-foreground` label. Links, selection, and unread use
  `--blue`. Danger solid buttons use `--red` with `--on-danger` text. Selected
  segmented controls and list rows: text mixed into the current surface
  (`color-mix(in srgb, var(--text) 14%, var(--surface))`, dark 20%) or
  `--blue-soft` + `--blue-border` for link-like selection.
- **Icons:** inline SVG (currentColor), not emoji, not icon fonts. Icon-only
  buttons need an accessible name.
- **Empty states:** centred icon mark + title + one-line hint. No dashed
  placeholder boxes.
- **Tabs:** match host AppPane tabs — no boxed chrome, hover `--hover`,
  selected text-mix surface with inset `0.5px` hairline. Do not use a thick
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
- Parallel theme systems, custom palette presets or hex palettes of your own,
  or hard-coded hex in component CSS
- `prefers-color-scheme` as the only dark-mode source
- Disabling zoom, hover-only actions, missing focus rings
- Mixing a generated landing-page style (glass, aurora, clay, brutalism) into
  the host canvas
