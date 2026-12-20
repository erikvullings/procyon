# 0515 Terminal behaviour: line endings, scrollback, search, rendering, links

Status: open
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

## Agent Notes
- 2026-12-20 claude: drafted from the terminal review.
