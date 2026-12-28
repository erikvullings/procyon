# 0525 Settings export, import, backups and portable mode

Status: done
Priority: low
Subsystem: backend, frontend, settings
Depends on: none

## Context
Procyon now has many hand-made settings: keybindings, toolbar layout, themes (0511), favourites,
connections, sync profiles, rename presets, file templates, agent permission rules, vocabularies,
MCP servers. There is no way to move them to a second computer, share a setup with a colleague, or
recover after a bad migration. Settings are not backed up before a schema migration. There is no
portable mode for running from a USB stick or a locked-down work machine.

## Acceptance Criteria
- "Export settings…" writes one file (JSON inside a zip) with selectable sections. Connections are
  exported **without** secrets; credentials are never exported.
- "Import settings…" shows a preview per section (added, changed, removed) and merges or replaces per
  section; incompatible versions are migrated with the existing migration machinery.
- Before every settings migration, and daily while settings change, a rotating backup (last 10) is
  kept in the app data folder, with "restore backup" in settings.
- Portable mode: a `portable` marker file next to the executable, or `--data-dir`, puts settings,
  caches, logs and the semantic data root in that folder, and uses an encrypted-file credential
  store (0522) instead of the OS keyring.
- Tests: export/import round trip; secrets absent from the export; migration backup created;
  portable data dir honoured by both hosts.

## Start here
- Settings service and migrations: `crates/fm-settings/src/lib.rs` and the settings service in
  `crates/fm-application/src/settings/`.
- Settings UI: `frontend/src/features/settings/settings-editor.ts`.
- Data directories: where the app resolves its data folder (search `app_data_dir` in
  `apps/fm-desktop/src-tauri/src` and the server config).

## Steps
1. Export: `export_settings(sections: Vec<Section>) -> Vec<u8>` producing a zip with
   `manifest.json` (version, sections, created) and one JSON per section. Sections: general,
   keybindings, toolbar, themes, favourites, connections (no secrets: strip every credential reference
   value), sync profiles, rename presets, templates, agent rules, vocabularies, MCP servers.
2. Import: parse, migrate per section with the existing migration functions, return a preview (added,
   changed, removed) per section; apply with merge or replace per section.
3. Backups: before every migration and once a day when settings changed, write
   `backups/settings-<timestamp>.zip` (keep last 10). "Restore backup" lists them.
4. Portable mode: if a file named `portable` exists next to the executable, or `--data-dir <path>` is
   given, all data paths resolve under it, and the credential store is the encrypted file store
   (0522).

## Verify
- Tests: round trip; exported connections contain no secret values (scan the zip for the test
  password string); migration creates a backup; portable data dir honoured in both hosts.
- `cargo nextest run -p fm-settings`, `-p fm-application settings`; `pnpm api:check`;
  `pnpm --dir frontend exec vitest run src/features/settings`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the settings review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-28 (Claude): done. `fm-settings/src/bundle.rs` (13 sections, zip with `manifest.json` and one JSON per section; merge/replace; backups in `<settings>/backups`, last 10), `data_dirs.rs` (portable root), service `service/settings_bundle.rs`, dialog `frontend/src/features/settings-transfer/` ("Export and import settings…": export writes into the active folder, import takes the selected .zip). Decisions: imported MCP servers and automation rules arrive disabled (a shared bundle must not run anything); exports drop credential references and MCP env/headers; backups keep references so a restore works. Tried over HTTP against fm-server with `--data-dir` (nothing written to HOME).
  Gaps: the daily backup is triggered by `settings.json` saves only; after an import the window reloads, a restart may still be needed for some services; portable mode has no passphrase prompt (without `FM_CREDENTIALS_PASSPHRASE`/`_KEY_FILE` credentials last until exit), Tauri's own window-state and webview data stay in the profile, the vault "remember" option can still use the OS keyring, `fm` CLI ignores it, and a running installed desktop app captures a portable launch (single-instance). Desktop app not tried.
- 2026-12-28 (Claude, wave 5 review): fixed: a bundle can no longer set editor/terminal commands or terminal write/auto-run flags, add allow rules or grants, keep `allowTrash`, or move a connection to another host while keeping its saved password; merge matches by id before name; a local rule whose recipe changed is switched off; Replace removes documents the bundle lacks; remove-application-data honours portable mode. Open: imported recipes are not validated (running one shows the preview; enabling a rule validates).
