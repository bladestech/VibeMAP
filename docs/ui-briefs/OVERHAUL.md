# UI overhaul — polish brief (round 4)

The shell has been restructured (commit 219045d). Five agents now polish one area each, in
parallel, in the same checkout. Read `web/DESIGN.md` §1 for the design language first.

## What changed in the shell (do not undo)
- **Navbar** (`main.ts`, `styles/shell.css`): brand + world switcher, a centred search *field*
  (opens the palette), a `.nav-view` group holding 3D + Relief (inserted by `terrainui.ts`),
  Measure, Copy link and a **settings popover** (`.popover`, `Popover` in `shell.ts`).
- **Sidebar** (`shell.ts`): a left icon **rail** (Layers, Players, Waypoints; more tabs later)
  and one **docked panel** beside it (`.sidebar-dock > .panel`, 320px wide, full height
  between navbar and bottom chrome). On phones (≤720px) the rail is a bottom tab bar and the
  panel is a bottom sheet. Panels no longer need their own absolute positioning.
- `--left-inset` on `#app` is where free map starts on the left (rail, plus panel when
  open). Left-hand chrome (HUD, left widget corners) uses it. `--tabbar-h` exists on phones.
- `.sidebar-open` on `#app` while a panel is open; `.hide-widgets`, `.hide-minimap`,
  `.hide-hud` from settings.
- **Glass**: `.glass` = tint gradient + `--surface` + `--glass-blur` (12px) + edge
  highlights. `.glass-dense` for big, mostly opaque surfaces (8px blur). Reduced-transparency
  and no-backdrop-filter fallbacks exist. Keep it light: never raise blur radius, never nest
  a blurred element inside another blurred element (the inner blur is wasted work), never
  animate `backdrop-filter`, and prefer `.glass-dense` for anything bigger than ~300×300.

## Theme direction: carbon green, like the logo
The logo (`docs/brand/logo-256.png`) is near-black carbon with deep green panels (~#082810)
and an emerald stroke (#1a8c32). Tokens now follow it: carbon surfaces (`--surface`,
`--surface-solid` #070e09), emerald accent `--grass` #34d562 / `--grass-deep` #1a8c34,
green-tinted borders and a faint top-lit emerald sheen in `--glass-tint`. Use those tokens;
don't introduce lime/yellow-greens, blue-greys or new hard-coded greens. Other accent colours
(amber, diamond, redstone, ender) stay for meaning (warnings, 3D, danger, The End), used
sparingly. Subtle green glows (`--glow`) on selected/active states fit the look.

## Design goals for every area
1. **Consistency.** Use the tokens: colours (`--text`, `--text-dim`, `--text-faint`,
   `--border`, `--border-strong`, `--hover`, `--active`, `--grass`, ...), `--radius`
   (14) / `--radius-sm` (9), `--spring` / `--ease-out`. Spacing on a 4px grid. Type scale:
   10 (overline, uppercase, 0.1em tracking), 11, 12.5 (body), 13–14 (titles), 16+ (hero).
   Controls 28/32/36/42px tall. Icons 15–17px in buttons.
2. **States.** Every interactive element has hover, pressed, focus-visible, disabled and
   (if applicable) selected states. Empty states have an icon + one helpful line.
3. **Motion.** Springy entrances, quick exits (≤200ms), nothing that loops forever except
   live indicators. Respect `prefers-reduced-motion` (a global rule already exists).
4. **Light theme parity.** Check both themes; `:root[data-theme='light']` overrides exist.
5. **Phone (≤720px).** Nothing may cover more than ~a third of the map by default. Touch
   targets ≥ 40px.
6. **Accessibility.** Real buttons, aria labels, `aria-pressed`/`aria-expanded` kept in
   sync, contrast ≥ 4.5:1 for body text.
7. **Performance.** No layout thrash in per-frame code (`frame()` methods run at 60fps:
   no `offsetWidth` reads after writes, no innerHTML per frame), no new heavy shadows on
   per-frame-moving elements, no extra `backdrop-filter` layers.

## Rules
- Edit **only** the files listed for your area. Shared files (`main.ts`, `shell.ts`,
  `styles/tokens.css`, `styles/shell.css`, `ui.ts`, `util.ts`, `icons.ts`, `types.ts`,
  `api.ts`, `mock.ts`) belong to the lead: if you need a change there (a new token, icon or
  hook), describe it in your final report instead.
- Keep public class/method names used by `main.ts` working (check with grep).
- `cd web && npx tsc --noEmit` and `npm run build` must pass. Run them before finishing.
- The Vite dev server is already running at http://localhost:5173 (demo mode with mock
  data). Do **not** start or stop servers, and do **not** use the browser tab named `seed`
  or resize it — the lead uses it. You may open your **own** tab with
  `mcp__Claude_Browser__tabs_create` and inspect the DOM/computed styles with
  `javascript_tool` / `read_page` there; screenshots of a background tab may be stale.
- Do not commit. Finish with a short report: what you changed, anything you need from the
  lead, anything you're unsure about.

## Areas
**A — Panels**: `panels.ts`, `waypoints.ts`, `players.ts`, `styles/panels.css`.
Layer tree, player list, waypoint list and panel chrome, now living in the docked sidebar
(and the phone sheet). Also the on-map player markers (`players.ts`, `.player-marker`
rules). Make rows breathe, align counts, nicer tri-state checkboxes, clearer hierarchy,
better player rows (health/armor, world, coords), empty states, the filter field. On phone
add a grab handle look at the top of the sheet.

**B — Widgets**: `widgets.ts`, `styles/widgets.css`. Plugin widget windows (clock,
weather, key/value, progress, lists). Make them feel like one family with the new glass,
tighten headers, improve the clock and weather cards. On phones widgets currently cover
half the map: make them compact by default there (e.g. start collapsed to a one-line chip
showing the title + key value, tap to expand) — keep collapse/close working.

**C — Editor**: `editor.ts`, `editui.ts`, `styles/editor.css`. The "Enter editor" button
currently sits bottom-centre and collides with the coordinates bar when the sidebar is open:
move it into the navbar's right end (insert before `.nav-settings`; keep it red-tinted and
clearly visible, compact: icon + "Edit", icon only ≤960px) — `mountEnterButton` gets `app`,
so find `.navbar` from there. Polish the editor toolbar (must clear the rail on the left:
use `--left-inset`), property sheet, modals, login, layer manager, rich-text editor.

**D — Overlays & search**: `search.ts`, `popup.ts`, `styles/overlays.css`. Search palette
(command-palette feel, grouped results, keyboard hints, recent searches if cheap), marker
popups, hover tooltip, toasts, context menu. Toasts must not collide with bottom chrome.

**E — Terrain, minimap & HUD**: `terrainui.ts`, `minimap.ts`, `styles/terrain.css`,
`styles/hud.css`. The 3D dock, compass, minimap, coordinates HUD, zoom bar, splash and
debug HUD. The 3D/Relief buttons in `.nav-view` should read as a segmented 2D/3D control
plus a Relief toggle. Keep the `--left-inset` contract block at the end of `hud.css`. The
terrain dock must fit between the HUD and the minimap, or move somewhere better.
