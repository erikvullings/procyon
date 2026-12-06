# Theming

The frontend has one visual token system in `frontend/src/themes/theme.css`. Components consume
`--fm-*` variables and must not declare literal theme colours. A Vitest source guard scans
non-generated frontend TypeScript and CSS and rejects hex colour literals outside `src/themes/`.

## Theme registry

`frontend/src/themes/theme-registry.ts` is the single source of truth for theme-dependent colours.
Each theme is a complete `ThemeDefinition` (`id`, `name`, `base`, `colours`, `materialized`), and
the colour map is typed: a theme that omits a `ColourToken` fails to compile.

- `THEME_IDS` lists the selectable named themes. The ids are the serialized settings values and
  must match the Rust `Theme` serde names and the generated `ThemeDto` (a test checks this).
- `light` and `dark` are written out in full.
- Named palettes (`claudeCode`, `solarizedLight`, `solarizedDark`, `dracula`, `nord`,
  `gruvboxDark`) are described by a `Palette` of about two dozen colours. `paletteColours` derives
  every other token, so a new theme is a palette entry, not a 60-token block.
- `FIXED_COLOURS` holds colours that do not change with the theme (Finder tags, the corpus palette).
- `applyThemeDefinition` writes the tokens as inline custom properties on `<html>`. Inline values
  beat every stylesheet rule, so `theme.css` no longer carries colour blocks.
- `resolveTheme(setting, systemPrefersDark)` turns a settings value into the theme to paint.

`theme.css` keeps only non-colour tokens (type, spacing, radii, metrics). Its rules must not
contain hex or `rgb()` literals; a test enforces that, and that every `var(--fm-*)` reference is
defined somewhere in the frontend.

`frontend/src/themes/apply-theme.ts` exposes `applyActiveTheme(setting)`. It sets the
mithril-materialized base (`light` or `dark`, or `auto`) and paints the resolved theme. Call it
whenever the setting changes, at startup, and when the system preference changes while the setting
is `auto`.

### Adding a named theme

1. Add the id to `THEME_IDS` and a `NAMED_PALETTES` entry in `theme-registry.ts`.
2. Add the same variant to `Theme` in `crates/fm-settings/src/lib.rs`, `ThemeDto` in
   `crates/fm-transport-dto/src/settings.rs`, and both maps in
   `crates/fm-application/src/settings/settings_mapping.rs`.
3. Run `pnpm run api:export && pnpm run api:generate`.
4. Run the theme tests. They check WCAG AA for text on surfaces, selections, the cursor row and
   the editor selection in every theme.

Claude Code's palette is an approximation of its warm terminal look, not an extracted copy. Tune
its values in the registry.

## Runtime themes

The root `data-theme` attribute still drives the `[data-theme]` selectors in the stylesheets. It
carries the base, `light` or `dark`, so named themes keep working with existing rules.

- `data-theme="light"` selects the light base.
- `data-theme="dark"` selects the dark base.
- no `data-theme` attribute means follow system, with `auto` resolved by `prefers-color-scheme`.

`mithril-materialized`'s `ThemeManager` owns that attribute. It is set through `applyActiveTheme`,
so Materialized controls and custom file-manager UI switch together without a reload.
Materialized's `--mm-*` variables map back to the corresponding `--fm-*` tokens, including
backgrounds, surfaces, text, borders, inputs, selection, hover, accent, and error colours.
Only mithril-materialized's `core.css`, `forms.css`, `components.css`, and `utilities.css` modules
are imported. They cover the application's form controls, modals, buttons, theme switcher, and
toasts without loading the unused picker and advanced-component groups.
`frontend/src/themes/mithril-materialized-procyon.css` loads afterwards as the application-owned
density and shape layer for mm components in use.

## Token contract

The palette tokens are `--fm-background`, `--fm-surface`, `--fm-surface-elevated`, `--fm-text`,
`--fm-text-muted`, `--fm-border`, `--fm-accent`, `--fm-selection`,
`--fm-selection-inactive`, `--fm-hover`, `--fm-error`, `--fm-warning`, and `--fm-success`.
`--fm-default-folder-icon` colors only the built-in directory glyph (muted amber in both
light and dark palettes); custom theme icons and native/thumbnail images retain their own colors.
The focused cursor row still overrides the glyph with its high-contrast foreground.
Density and shape use `--fm-row-height`, `--fm-font-family`, `--fm-font-size`, `--fm-radius`, and
`--fm-shadow`.

Use `--fm-selection` only in the active pane. The shared row convention uses `.fm-selected-row`
for selection and `.fm-pane[data-active="true"]` to promote it from the inactive to active
selection token. Selection has an inset edge marker; `.fm-cursor-row` uses a dashed outline.
Consequently selection and keyboard cursor remain distinguishable without relying on colour.

## Accessibility verification

WCAG AA requires at least 4.5:1 contrast for normal text. The theme test calculates relative
luminance from the shipped token values and enforces that threshold for text on the normal surface,
active selection, and inactive selection.

The table below records the light and dark palettes. Named themes are checked by the same test
against the same pairs, plus the editor selection, cursor row and folder glyph.

| Theme | Surface | Active selection | Inactive selection |
| --- | ---: | ---: | ---: |
| Light | 16.27:1 | 12.24:1 | 13.20:1 |
| Dark | 14.40:1 | 7.57:1 | 9.64:1 |

Known gap: the light theme's `--fm-selected-row-text` on its selection is about 3.8:1, below AA. It
is not covered by the current test, and changing it changes the shipped light look.

When `prefers-reduced-motion: reduce` is active, the theme stylesheet reduces transitions and
animations to effectively zero duration and disables smooth scrolling.

## Directory entry icons

Per-entry glyphs in the directory table (`frontend/src/features/directory-table/entry-icons.ts`)
are resolved from `entryIconRegistry`, a mutable registry exported from that module rather than
hard-coded in `directory-table.ts`. It holds three maps:

- `kindIcons`: keyed by `EntryKind` (`directory`/`symlink`/`file`), used before any extension/MIME
  match and as the final fallback.
- `extensionIcons`: keyed by lowercased file extension without the leading dot (`png`, `zip`, `pdf`,
  ...), consulted first for `file` entries.
- `mimePrefixIcons`: keyed by a MIME type prefix (`image/`, `audio/`, ...), consulted when an
  entry's extension has no registered icon.

A theme or plugin package overrides or extends the built-in set by mutating these maps directly at
startup, for example:

```ts
import { entryIconRegistry } from '../features/directory-table/entry-icons';
import { psdIcon } from './my-theme-icons';

entryIconRegistry.extensionIcons.set('psd', psdIcon);
```

`createDefaultEntryIconRegistry()` returns a fresh, independent registry (used by tests) built from
the same defaults as the shared `entryIconRegistry` singleton. Every icon renderer has the shape
`(attrs?: IconAttrs) => m.Children`, matching the plain SVG helpers in
`frontend/src/components/icons.ts` (`.fm-icon` class, `currentColor` fill, consistent `viewBox`).
`entryIcon()` adds `.fm-default-folder-icon` only when a directory resolves to the built-in
`folderIcon`; plugin replacements, even if they use `.fm-icon-folder`, are not recolored.
Native OS icons (`runtimeCapabilities.nativeFileIcons`) and thumbnails replace the glyph when
available; the built-in folder tint applies only to the fallback SVG, not these images.

### Plugin icon fills keep contrast (task 0373)

Plugin SVG icons keep their own colours, but each hex `fill` is checked against the surface the
icon sits on and replaced by the row text colour when it is below 3:1 (WCAG 1.4.11). The surfaces
are `pane`, `selected` and `cursor` (`IconBackground` in `components/icons.ts`), derived from the
active theme in `themes/icon-fill.ts`. Results are cached per surface and rebuilt only on theme
change, so a render is a map lookup. Pass `background` in `IconAttrs` to pick the surface; the
default is `pane`. The theme test suite checks that every theme's row text reads on every
surface, and that every vendored Catppuccin fill resolves to at least 3:1.

### Distributable icon theme plugins (task 0095)

Icon themes are installed at runtime from **plugin packages**, not compiled into the frontend
bundle. Any plugin directory under `plugins/` (or the user plugin directory) may declare
`[contributions] icon_theme = true` in its `plugin.toml`; unlike action/column plugins, an
icon-theme-only plugin needs no `entrypoint` — there is no code to execute, only a manifest and a
set of SVG assets.

#### Manifest schema

A theme plugin ships a sibling `icon-theme.json` next to `plugin.toml`, modeled on VS Code's file
icon theme format but trimmed to what `entryIconRegistry` resolves:

```json
{
  "iconDefinitions": {
    "folder": { "iconPath": "icons/folder.svg" },
    "file": { "iconPath": "icons/file.svg" },
    "typescript": { "iconPath": "icons/typescript.svg" }
  },
  "folder": "folder",
  "file": "file",
  "symlink": "symlink",
  "fileExtensions": { "ts": "typescript" },
  "fileNames": { "Cargo.toml": "cargo" },
  "mimePrefixes": { "image/": "image" }
}
```

- `iconDefinitions`: maps an arbitrary definition key to an `iconPath` relative to the plugin
  directory. The path must resolve inside that directory — `..` segments and absolute paths are
  rejected.
- `folder`, `file`, `symlink`: definition keys used as the default glyph for each `EntryKind`.
- `fileExtensions`: lowercased extension (no leading dot) to definition key, feeding
  `entryIconRegistry.extensionIcons`.
- `fileNames`: exact, case-sensitive file name to definition key, feeding
  `entryIconRegistry.fileNameIcons` and matched ahead of `fileExtensions`.
- `mimePrefixes`: MIME-type prefix to definition key, feeding `entryIconRegistry.mimePrefixIcons`
  (an fm-specific fallback tier; not part of VS Code's format).

`discover_plugins` parses and validates `icon-theme.json` whenever `icon_theme` is declared, using
the same "invalid plugin → disabled with a diagnostic, never fail startup" pattern as action/column
plugins: an empty `iconDefinitions`, an unsafe `iconPath`, or any `file`/`folder`/`symlink`/
`fileExtensions`/`fileNames`/`mimePrefixes` value referencing an undeclared definition key disables
the plugin with a diagnostic instead of aborting discovery.

#### Serving theme assets

The theme's JSON and each referenced SVG are served read-only, strictly contained to the plugin's
own directory — an `HTTP GET /api/v1/plugins/{pluginId}/icon-theme/asset?path=...` route
(`fm-server`) and an equivalent Tauri `get_plugin_icon_theme_asset` command, both backed by
`Service::plugin_icon_theme_asset`, which rejects any `path` that is not one of the theme's
declared icon paths (including path-traversal attempts), **and requires the plugin to be
currently enabled** — a disabled plugin's assets 404 even if the path is otherwise valid.
`PluginDescriptorDto` carries the plugin's icon theme (id + definitions) so the frontend can list
it without a second discovery mechanism; unlike asset serving, listing is gated only on the
plugin being validly discovered (`is_valid()`), not on enablement, so a theme can be previewed/
selected in Settings before its plugin is enabled — the Settings Editor labels it "(plugin
disabled)" in that case, and the directory table falls back to the built-in generic icons until
the plugin is actually enabled.

#### Security: sanitizing third-party SVGs

Icon markup now comes from a third-party plugin directory rather than a vendored, build-time
constant, so it cannot be handed to `m.trust()` as-is — that would be an XSS vector. Before install,
`frontend/src/themes/svg-sanitizer.ts`'s `sanitizeSvgMarkup()` parses each SVG and rebuilds it from
an allow-list: only `svg`/`path`/`g`/`circle`/`rect`/`polygon` elements and their presentation
attributes (`fill`, `stroke`, `stroke-width`, `d`, `viewBox`, etc.) survive; `<script>`,
`<foreignObject>`, and any `on*` event-handler attribute are stripped unconditionally. This runs
once per icon at theme-install time, not per render.

#### Installing a theme

`frontend/src/themes/plugin-icon-theme.ts`'s `installPluginIconTheme(client, pluginId, iconTheme)`
is the generic, data-driven replacement for the old hardcoded `installCatppuccinIconTheme()`: it
fetches each declared icon asset through `FileManagerClient.getPluginIconThemeAsset()`, sanitizes
it, and installs renderers into `entryIconRegistry` keyed the same way `fileExtensions`/
`mimePrefixes` describe. `restoreDefaultIconTheme()` (in
`frontend/src/features/directory-table/entry-icons.ts`) removes the theme-only entries and
restores the built-in generic set, unchanged from 0085/0092's original restore contract.

`Settings.iconTheme` is an open plugin-id string rather than a closed enum; `'generic'` is the
reserved built-in default that requires no plugin lookup. The Settings Editor's icon-theme
`Select` is populated from `plugins.filter(p => p.iconTheme !== undefined)` — any discovered
icon-theme plugin appears automatically, with no core-repo change required to add a theme.

#### Worked example: the Catppuccin theme package

`plugins/catppuccin-icons/` is a real, distributable plugin package built entirely with this
mechanism — a worked example for third-party theme authors:

```bash
plugins/catppuccin-icons/
├── plugin.toml       # id = "catppuccin.icons", contributions.icon_theme = true, no entrypoint
├── icon-theme.json   # iconDefinitions + file/folder/symlink + fileExtensions + mimePrefixes
└── icons/*.svg       # one SVG per definition key, Catppuccin Mocha palette baked into each
                       # icon's own stroke/fill attributes (no CSS var indirection)
```

Each SVG is a standalone `<svg viewBox="0 0 16 16">...</svg>` document vendored verbatim from the
MIT-licensed [`catppuccin/vscode-icons`](https://github.com/catppuccin/vscode-icons) project (see
`plugin.toml` for the full attribution). Adding or updating a theme is purely a matter of shipping
this kind of package — no PR into this repository, no TypeScript, no rebuild.
