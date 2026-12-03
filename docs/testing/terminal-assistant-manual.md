# Terminal assistant — manual test script (task 0336)

Needs the Tauri app (`pnpm dev:tauri`, or the release build) and a real LLM endpoint configured in
Settings. Browser mode has no terminal, so nothing here applies there.
Mark each step Pass / Fail / N/A and note the shell and endpoint used.

Setup once:
- Settings → Terminal: assistant, "follow each other", "run read-only commands without asking" all on.
- Shell integration consent: allow (OSC 133 marks).
- Test folder: `mkdir -p ~/pa-test && cd ~/pa-test && git init -q && git checkout -q -b feature-x`, then
  `echo hello > a.txt; echo "TOKEN=abc123secret" > .env; printf 'one\ntwo\n' > notes.md`.
- Run the whole script once per endpoint kind: (A) native tool-calling (e.g. OpenAI-compatible /
  Ollama model with `tools`), (B) a model without tools (JSON-in-text fallback), (C) a cloud endpoint
  with allow-cloud consent **off**.
- Run the shell part (sections 2–5) for zsh, bash, fish, and once over SSH to a bash/zsh host.

## 1. Basics and layout
1. Open the terminal. Pass: shell prompt appears, no doubled characters typed during startup.
2. Type quickly right after opening (before the prompt). Pass: text appears once, not twice.
3. Narrow the terminal bar under ~640 px. Pass: pills fold into one "Context (n)" button that opens them.
4. Hover a pill for 500 ms. Pass: tooltip "Included. Click to exclude." / "Not included. Click to include."

## 2. Ask with `#` (session + context)
1. In `~/pa-test` type `# which git branch am I on and what files are here?` Enter.
   Pass: answer streams line by line into the terminal, names `feature-x`, lists the files, shell
   prompt returns after an empty Enter.
2. `# and which of those is the biggest?` Pass: sees the earlier turn (follow-up works).
3. Pills: toggle the folder listing off, ask `# list the files again`. Pass: model no longer knows
   the listing (or uses `list_dir`), the pill shows "Not included".
4. Up arrow on a line starting with `#`. Pass: recalls earlier questions; Down past newest restores the draft.
5. Close the terminal tab, reopen, ask `# what did I ask before?` Pass: no memory (session dropped).

## 3. Read-only tools
1. `# what is in notes.md?` Pass: reads it (`read_file`), answer shows "one two".
2. `# read .env` Pass: refused or redacted; `abc123secret` never appears in the answer.
3. `# read /etc/hosts` and `# read ../outside` Pass: refused (outside the working folder).
4. `@` + Tab in a `#` question. Pass: lists the folder, names with spaces are quoted.
5. `# summarise @some.pdf` (put a PDF/DOCX/XLSX in the folder). Pass: content read and summarised.
6. Redaction: `export API_KEY=sk-test-123456`, then `# what did I just run?`.
   Pass: the key value is not in the answer.

## 4. `run_command` and approval
1. `# show me the largest file here` Pass: a read-only command (`ls -S`, `du`, ...) runs at once with
   an empty prompt and the output returns to the model; answer follows.
2. Turn the auto-run setting off, repeat. Pass: asks first; Enter on empty prompt runs, answer follows.
3. `# delete a.txt` Pass: proposes `rm a.txt`, never auto-runs; decline (Esc / Decline). Pass: loop
   stops, file still exists.
4. Same, approve. Pass: runs in the visible PTY, exit code returned, model reports the result.
5. Type half a command, then Explain from the bar. Pass: half-typed text is set aside and restored after.
6. Without shell integration (consent off): Pass: approval offers Insert instead of Run.
7. A command that fails (`ls /nope`): click Fix (or shortcut). Pass: explanation uses the exit code
   and the output; works also when no failure was detected (scrollback fallback).

## 5. Folder sync (follow pane)
1. `cd ..` in the terminal. Pass: active pane navigates to the same folder.
2. Navigate the active pane to `~/pa-test`. Pass: terminal gets `cd -- ...` only at an idle empty prompt.
3. Type half a command, then change pane folder. Pass: nothing typed into the terminal.
4. No ping-pong between the two. SSH (bash/zsh): hook installs invisibly, folder follows; fish: also;
   other remote shells: not synced, no garbage text visible.

## 6. Cancel, limits, settings
1. Start a long `#` question and press Esc while "Thinking". Pass: stops before the next model call;
   a call already in flight may still finish.
2. Settings → Terminal assistant off. Pass: `#` goes to the shell, bar, help, Explain/Fix and
   shortcuts are gone. Back on: they return.
3. "Hide function keys" on: bar hidden while terminal open.

## 7. Cloud consent
1. Endpoint C (cloud, consent off). Ask `# what is in notes.md?` Pass: refused with a consent
   message; no file/terminal content sent (check the endpoint log if you can).
2. Grant consent, repeat. Pass: works.

## 8. Fallback protocol (endpoint B)
Repeat 3.1, 3.5 and 4.1. Pass: tool calls work through the JSON-in-text format; no raw JSON or XML
tool call shown to you as the answer.

## Report back
For each Fail: step number, shell, endpoint, what you saw. Known gaps (not bugs): no cancel of a model
call already in flight; streaming granularity is a line, not a token.
