# 0525 Settings export, import, backups and portable mode

Status: open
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
