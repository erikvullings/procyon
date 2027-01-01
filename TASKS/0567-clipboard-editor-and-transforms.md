# 0567 Clipboard editor with text and file transforms

Status: open
Priority: medium
Subsystem: frontend, backend
Depends on: none

## Context
View and edit the clipboard, save it as a file or note, and run a few everyday transforms instead of visiting a website. Replaces the broader "IT-tools pane" idea: no clone of it-tools.tech.

## Acceptance Criteria
- A tab in one pane shows the current clipboard: text (editable), images (view and save only), copied files (read-only list); rich text is edited as plain text.
- "Save as file" and "Save as note"; never overwrites silently.
- Input on top, transform picker, output below; input comes from the clipboard, a file or typing; output can be copied or saved.
- Transforms: Base64 (text and images), URL encode/decode, JSON format/minify, hashes, UUID, timestamp/date conversion.
- No clipboard history, and clipboard content never reaches logs, events, the index or the agent.
- Desktop and browser: the browser uses the person's clipboard (never the server's), with a paste box where reading is refused.
- i18n in all locales.

## Implementation Notes
- Existing clipboard code is files and vault secrets only: `frontend/src/features/clipboard/`, `apps/fm-desktop/src-tauri/src/{secret_clipboard,linux_clipboard}.rs` (`clipboard_rs`).
- Do not copy code from it-tools (GPL-3.0 as far as known; Procyon is MIT).
- No new sendril tools.

## Agent Notes
- 2027-01-01: Written from a design interview with the user; decisions above are agreed. Not started.
