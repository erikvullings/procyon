# 0515 Terminal behaviour: line endings, scrollback, search, rendering, links

Status: done
Priority: medium
Subsystem: frontend, desktop, terminal
Depends on: 0511

## Context
The embedded terminal (0126) uses xterm.js 6 with only the fit addon. From `terminal-drawer.ts`:
- `convertEol: true` is set. That option turns every bare `\n` into `\r\n`; it is meant for output
  that is not coming from a PTY. A PTY already sends `\r\n` where needed, and full-screen programs
  (vim, htop, less, tmux) rely on bare line feeds moving the cursor down without a carriage return.
  With the option on, their screens can render shifted.
- `scrollback` is not set, so xterm's default of 1 000 lines applies: a build log scrolls away.
- No search in terminal output (`@xterm/addon-search`).
- DOM renderer only; large outputs are slow. The WebGL addon (with canvas fallback) is the norm.
- No `unicode11` addon, so emoji and some CJK characters take the wrong width and misalign prompts.
- URLs are not clickable (`@xterm/addon-web-links`); Procyon has path detection, but plain links
  are not handled.
- Theme and font are read once at creation (see 0511).
- One terminal per tab; no split.
- The HTTP host has no embedded terminal (`openTerminal: false`), so the browser and desktop hosts
  differ (spec rule 9).

## Acceptance Criteria
- Verify the `convertEol` effect with vim/htop/less in a test PTY. Unless a reason to keep it turns
  up, remove the option for PTY sessions.
- Scrollback setting (default 10 000 lines).
- Find in terminal (Ctrl/Cmd+F while focused) with next/previous and case and regex options.
- WebGL renderer with automatic fallback when the context is lost or unavailable.
- `unicode11` active; emoji prompts (starship, oh-my-posh) line up.
- Clickable URLs (open in browser, with a modifier) next to the existing path links.
- Optional: split the terminal area horizontally/vertically within a tab; copy on select; visual bell.
- HTTP host: an opt-in local terminal over WebSocket, disabled unless the server binds to loopback
  or the person enables it explicitly, with the same session-token auth. The docs say clearly that
  it is remote code execution for anyone holding the token.
- Tests for the settings and the search addon wiring; a PTY test for line endings.

## Start here
- `frontend/src/features/terminal/terminal-drawer.ts` (xterm options incl. `convertEol: true`).
- Desktop PTY: `apps/fm-desktop/src-tauri/src/` (search `pty`).
- HTTP client capabilities: `frontend/src/api/client/http-file-manager-client.ts`
  (`openTerminal: false`).

## Steps
1. Test the line-ending behaviour: in a desktop PTY session run `printf 'a\nb'` and `vim` with and
   without `convertEol`; record what you see in Agent Notes. Unless a concrete reason to keep it
   appears, remove `convertEol` for PTY sessions (keep it only for non-PTY output views, if any).
2. Add a `terminal.scrollback` setting (default 10 000) and pass it to the `Terminal` constructor.
3. Add `@xterm/addon-search` with a find bar (Ctrl/Cmd+F while the terminal has focus): next,
   previous, case, regex.
4. Add `@xterm/addon-webgl`; on `onContextLoss` dispose it and continue with the DOM renderer.
5. Add `@xterm/addon-unicode11` and set `terminal.unicode.activeVersion = '11'`.
6. Add `@xterm/addon-web-links`; open links with Cmd/Ctrl+click through the existing open-URL action.
7. Theme/font live updates are done in 0511; check they reach the terminal.
8. Optional in this task: split panes, copy on select, visual bell — each behind a setting.
9. HTTP host terminal: a WebSocket endpoint in `apps/fm-server` running a PTY, enabled only when the
   server binds loopback **or** `--enable-terminal` is passed; same session token; docs warn it gives
   shell access to anyone with the token.

## Verify
- `pnpm --dir frontend exec vitest run src/features/terminal`
- `cargo nextest run -p fm-server terminal` (for step 9)
- `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the terminal review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-27 claude: implemented.
  - `convertEol`: replayed real PTY captures into xterm with the option on and off. `printf`, `vim`,
    `less`, `top`: identical screens (no bare LF reaches the terminal). With `stty -opost`,
    `printf 'abc\ndef'` differs: on shows `def` at column 0, off keeps the column, as the program
    meant. No reason to keep it; removed. `htop` and `tmux` were not installed.
  - PTY and SSH sessions moved to `crates/fm-terminal`, shared by desktop and server. Replay history
    is now capped at 4 MiB (was unbounded).
  - Browser terminal: `/api/v1/terminal` WebSocket. Enabled on loopback only when no public hosts or
    roots are configured; otherwise needs `--enable-terminal` (stricter than step 9). No `#`
    assistant, shell history or save-as-note there.
  - Checked by hand in the browser host (macOS): WebGL active, emoji/CJK widths line up, find bar,
    Cmd+click links, bare LF. Not checked: desktop app, Windows, real starship/oh-my-posh prompts.
  - There were no path links in the terminal; only URL links were added.
  - Optional items (split, copy-on-select setting, visual bell) not done.
- 2026-12-28 claude: review fixes. A closed shell is killed and reaped before its PTY writer drops
  (dropping it types `\n` + EOF, which ran half-typed input); SSH channels are closed. Each shell
  has its own id (`fm-terminal/src/session.rs`); replay and live output share one lock; local input
  is written by a per-shell thread with a bounded backlog. Server: revocation closes the device's
  shells, 32 shells / 64 sockets / 1 h idle reaping, terminal token single-use for 30 s, and the
  default-on rule also needs authentication and no CORS origins. Browser views `detach` on
  disposal. Not checked: Windows, a real `sshd`, the desktop app by hand.
