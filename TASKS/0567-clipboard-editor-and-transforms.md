# 0567 Clipboard editor with text and file transforms

Status: done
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
- 2027-01-01: Done. "Toolbox" tab (`frontend/src/features/tools/`, `app/tools-wiring.ts`, action `client.tools`): master list + detail, one per workspace, shared with 0568. Transforms and clipboard reading run in the web view only; the only backend part is `create_file_with_content` (`crates/fm-application/src/files/new_file.rs`, `POST /api/v1/files/create`, never replaces, 20 MiB). Saves go to the folder active when the tab opened; notes to the notes root. File keys are left to the tab (`activeTabOwnsKeys`). Inputs from files are capped at 10 MiB; hashes need a secure context (no MD5). Accepted: a failed note save can leave its image behind.
- Not verified: desktop WKWebView clipboard read (user-gesture rules) and Windows; tried in the browser mock only.
- 2027-01-01: User changes after trying it. (1) The tool list is gone: a `Toolbox / <tool>` breadcrumb with a picker. (2) Clipboard history, reversing "No clipboard history" above: desktop records every 5 s while the app runs (`apps/fm-desktop/src-tauri/src/clipboard_history.rs`, native read, memory only, 50 entries / 20 MiB, entries marked secret skipped; two copies within 5 s keep the second). A browser cannot watch, so it lists only what the Toolbox read in this page (`features/tools/clipboard-history.ts`). Never over HTTP: both commands are desktop-only.
- Not verified: the history in the running desktop app on macOS, Windows or Linux.
