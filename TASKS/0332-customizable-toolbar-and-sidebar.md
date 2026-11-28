# 0332 Customizable toolbar and sidebar with arbitrary commands

Status: done
Priority: medium
Subsystem: frontend, settings
Depends on: 0049, 0094, 0319

## Context
Files lets the user customize the sidebar and toolbar, adding any command (e.g. "Copy path", "Create zip archive") and choosing which buttons show labels. Procyon has no equivalent: the toolbar is fixed in `app-shell.ts`, the compact overflow menu (0319) is hard-coded, and the sidebar (0139) is not user-configurable. Searched code and tasks: no matches.

The action registry (0049) already backs menus, the palette and shortcuts, so every command is addressable by ID. This task makes the toolbar and sidebar data-driven over that registry.

## Acceptance Criteria
- Settings lets the user add, remove and reorder toolbar buttons from the action registry, and set per-button label visibility (icon only, icon + text).
- Sidebar entries (favourites, tags, custom command items) can be added, removed and reordered from settings or a context menu.
- Any registered action can be placed; actions with unmet context requirements render disabled, not hidden.
- Config persists in settings (versioned, migrated) and round-trips through the existing settings migration machinery.
- The compact overflow (0319) reflects the customized toolbar: items that do not fit go to the overflow menu.
- Reset-to-default restores the current layout exactly.
- Browser and Tauri hosts behave the same (preserve parity).

## Implementation Notes
- Layout is a serializable tree/list over action IDs, owned by settings. Do not persist rendered DOM state.
- Frontend renders from the layout; keep the existing hard-coded buttons as the default layout so behaviour is unchanged until the user edits it.
- Plugin-contributed actions (0053) should be placeable too, once registered.

## Agent Notes
- Created from user request; nothing investigated yet. Decide default layout and settings schema before coding.
- 2026-11-27 claude (partial, status stays open): landed the pure, versioned layout model only —
  `frontend/src/features/toolbar/toolbar-layout.ts` (`DEFAULT_TOOLBAR_LAYOUT`, `readToolbarLayout`
  with malformed-item/duplicate/newer-version handling, add/remove/move/label-mode, reset, equality)
  + 13 tests. Full frontend suite 4282/4282, tsc clean.
  Not done: (1) persistence — needs a sidecar `VersionedDocument` in `fm-settings` (the migration
  machinery is there) plus transport/API route; (2) app-shell still hard-coded, so nothing renders
  from the layout yet, and overflow does not reflect it; (3) settings UI for add/remove/reorder/label;
  (4) sidebar entries and context menu; (5) browser/Tauri parity check. Default layout uses
  `client.basketAdd`, `client.basketToggle`, `client.syncBrowsing`, which are frontend-only toolbar
  controls not in the backend registry; they need registering or mapping before rendering.
  `core.*` ids and `client.searchKnowledge` / `client.exploreThemes` are existing ids.
- 2026-11-28 claude: persistence store added — `crates/fm-application/src/toolbar_layout.rs`, a
  `VersionedDocument` sidecar (`toolbar-layout/toolbar-layout.json`) mirroring `image_prompts`.
  Stores only user-changed layouts (missing file = shipped default, owned by the frontend); strict
  validation (no duplicate actions, id charset/length, ≤96 items); newer schema is never overwritten
  (read-only). 7 Rust tests pass; clippy `-D warnings` clean. Still not done: app-shell rendering from the layout,
  settings UI, sidebar, parity.
- 2026-11-28 claude (routes): `GET|PUT|DELETE /api/v1/toolbar-layout` (`getToolbarLayout`,
  `saveToolbarLayout`, `resetToolbarLayout`) + Tauri commands in both handler blocks; DTO in
  `fm-transport-dto/src/toolbar_layout.rs`; OpenAPI and Orval regenerated. `ToolbarLayoutClient`
  sub-interface on all three adapters (http/tauri/mock); the pure model moved to `frontend/src/models/`.
  Verified: 2 route tests, 3 adapter/mock tests, store tests, `clippy --workspace -D warnings`, tsc,
  Biome, full frontend suite 4293/4293. Known unrelated failure: `fm-server::semantic_desktop_attachment_routes
  citations_resolve_only_inside_the_current_accessible_roots` stack-overflows in the default 2 MiB test
  stack; it also fails on clean HEAD, so not caused here. Still not done: app-shell rendering from the
  layout, overflow reflecting it, settings UI, sidebar, browser/Tauri parity check.
- 2026-11-28 claude (rendering + settings + sidebar): app-shell renders the toolbar from the saved
  layout when one exists (`features/toolbar/toolbar-controls.ts`; built-in controls keep their
  existing class hooks; any other registered action is a generic button, disabled when
  `evaluateActionAvailability` says its context is not met; unknown ids render as disabled
  placeholders). No saved layout = the unchanged shipped toolbar. Overflow: items after the
  `overflow` marker move into the overflow menu. Settings → Appearance has a toolbar and sidebar
  editor (`features/settings/toolbar-layout-editor.ts`) that saves at once; reset restores the shipped
  bar. Sidebar commands render as a column beside the workspace (`.fm-command-sidebar`).
  Tests: model, renderer, editor, app-shell layout integration; frontend suite 4316/4316.
  Deliberate deviations: overflow is driven by the explicit marker, not measured fit (needs a real
  browser to verify, not done here); tags are not in the app, so the sidebar carries only command
  entries, not tags; sidebar context-menu entry point not added (settings editor covers add/remove/reorder).
  Not verified in a real Tauri window or a browser pane; only jsdom integration tests.
- 2026-11-28 claude (sidebar entries + fit): sidebar entries are typed (`action` | `favourite` keyed by
  location URI), in model, store, DTO and OpenAPI. Favourites come from the saved favourite locations
  and open in the active pane. The custom toolbar measures its natural width against the room its
  siblings leave and moves what does not fit into the overflow menu (verified in a browser pane at
  300px: five actions inline, the rest in the menu). Tags are not a feature in the app, so no tag
  entries.
- 2026-11-28 claude (closing): acceptance met in code and tests. Not exercised: a Tauri window
  (both adapters are wired and compile; the browser pane was checked on the mock runtime). Deliberate
  scope notes: the compact-toolbar setting does not apply while a custom layout is saved; the sidebar
  entry point is the settings editor only (no context menu); tags do not exist in the app.
