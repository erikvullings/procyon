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

## Agent Notes
- 2026-12-20 claude: drafted from the settings review.
