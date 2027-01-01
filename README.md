# Procyon

**A keyboard-first dual-pane file manager for local, remote, and cloud storage, with optional AI assistance.**

Procyon is a Total Commander-style workspace for Windows, macOS, and Linux, and runs in the browser
against a server or NAS. Browse large directories, move files between providers with resumable jobs,
inspect documents, open remote shells, and add local or cloud AI for search, chat, and summaries when
you want it.
Its name comes from the raccoon genus: a gatherer of things from many places, much like the
collection basket gathers files across folders and providers.

[![CI](https://github.com/erikvullings/procyon/actions/workflows/ci.yml/badge.svg)](https://github.com/erikvullings/procyon/actions/workflows/ci.yml)
[![License](https://img.shields.io/github/license/erikvullings/procyon)](LICENSE)
[![Latest release](https://img.shields.io/github/v/release/erikvullings/procyon)](https://github.com/erikvullings/procyon/releases/latest)

![Procyon showing two directories in its dual-pane file browser](site/image-1.png)

## Why Procyon

| Capability | Highlights |
| --- | --- |
| **Navigate quickly** | Dual panes, tabs, breadcrumbs, history, favourites, a directory tree, quick filtering, recursive search, and a command palette |
| **Handle large collections** | Virtualized lists tested with one million entries, grid view, thumbnails, folder grouping, sorting, Git status, and disk-usage treemaps |
| **Move data safely** | Cancellable and resumable copy, move, rename, duplicate, trash, archive, and synchronization jobs with explicit conflict handling |
| **Work across providers** | Local files, SFTP, FTP/FTPS, WebDAV, S3-compatible storage, OneDrive, archives, and mounted network volumes |
| **Inspect files in place** | Fast text with syntax highlighting for 40+ languages, hex dumps of binary files, SQLite databases (browse, search, filter, read-only SQL), image, video, PDF, archive, CSV/TSV, JSON, Excel, DOCX, and PPTX previews plus an integrated text editor |
| **Search by meaning and ask** | Optional local-only semantic search, enabled with consent per folder and powered by multilingual E5 by default. Knowledge search finds relevant passages; Ask produces retrieval-augmented answers with page-level citations. EmbeddingGemma 2 is an opt-in alternative for image, audio, and video indexing; five-gate qualification is pending, and CPU-only PDF page-image indexing is capped and slow. |
| **Adapt the workflow** | Configurable shortcuts, light and dark themes, native platform actions, an optional separate viewer window, and resource-limited Lua and JavaScript plugins |

Procyon never implements file mutations in the frontend. Every operation goes through the same
typed Rust engine, whether the app is running through Tauri, Axum, or the in-process mock client.

## Background work

The badge beside Operations shows active file operations and semantic indexing. Open it for
per-job progress and shortcuts to the Operations Centre or Semantic settings. A total or
percentage appears only when the job knows one; permanent deletion instead reports items
already removed. A folder being moved or deleted remains navigable and shows its current
state until the operation finishes.

Quitting the desktop app while work is active prompts for confirmation. File operations stop
and are shown as interrupted after restart; partial changes, including permanently deleted
items, are **not** rolled back or resumed automatically. Enrolled semantic folders are
reconciled again on desktop startup. Closing a browser tab does not stop work in a separately
running server, but restarting that server interrupts its file operations.

## Screenshots

| Embedded terminal | Document preview |
| --- | --- |
| [![Procyon with its embedded terminal open](site/image-2.png)](site/image-2.png) | [![Procyon previewing a Markdown document](site/image-3.png)](site/image-3.png) |

### Integrated editor

[![Procyon editing a Markdown document beside the file browser](site/image-4.png)](site/image-4.png)

## Quick start

New to Procyon? Start with the [task-based walkthroughs](docs/walkthroughs/README.md)
for a two-pane copy, finding files, remote connections, workspaces, and
optional semantic features. They are also available in the app's Help panel.

The default development runtime uses built-in mock data, so it does not need a Rust server.

```bash
git clone https://github.com/erikvullings/procyon.git
cd procyon
corepack enable
pnpm install
pnpm dev
```

Open <http://127.0.0.1:5180>.

### Choose a runtime

| Runtime | Command | Backend |
| --- | --- | --- |
| Mock | `pnpm dev` | In-process fixtures; no Rust process required |
| HTTP | `pnpm dev:server` and `pnpm dev:http` in separate terminals | Axum REST API and SSE on port 8787 |
| Desktop | `pnpm dev:tauri` | Tauri commands and event channels |

The HTTP development server disables authentication only on loopback. Production server mode
requires a session token and should be placed behind TLS. See
[Server-mode security](docs/architecture/security.md) for deployment guidance.

## Requirements

| Tool | Version | Purpose |
| --- | --- | --- |
| Rust | **1.98.1** | Pinned by `rust-toolchain.toml`; includes the macOS 27 Mach-O `LINKEDIT` alignment fix |
| Node.js | **22 LTS** | Frontend and repository scripts |
| pnpm | **12** | Pinned by `packageManager` in `package.json` |
| cargo-watch | Latest | Automatic Axum rebuilds during HTTP development |
| cargo-nextest | Latest | Rust test runner used by CI |

Install the two Cargo tools when you need the HTTP development loop or the Rust test suite:

```bash
cargo install cargo-watch
cargo install cargo-nextest --locked
```

<details>
<summary><strong>Desktop build prerequisites</strong></summary>

### macOS

Install Xcode Command Line Tools:

```bash
xcode-select --install
```

### Windows

Install Microsoft C++ Build Tools for Visual Studio 2022 and the WebView2 Runtime. WebView2 is
included with Windows 11.

### Linux

Install the WebKitGTK 4.1 development libraries and Tauri's system dependencies for your
distribution. The package names commonly include:

```text
webkit2gtk-4.1 build-essential curl wget file libssl-dev
libayatana-appindicator3-dev librsvg2-dev
```

See the [Tauri prerequisites guide](https://tauri.app/start/prerequisites/) for current
distribution-specific commands.

</details>

## Development commands

Run commands from the repository root.

| Command | Purpose |
| --- | --- |
| `pnpm dev` | Start Vite with the mock client |
| `pnpm dev:http` | Start Vite against the Axum backend |
| `pnpm dev:server` | Start the Axum backend with automatic rebuilds |
| `pnpm dev:tauri` | Launch the dev desktop app with Gemma semantic enabled (Metal images on arm64), beside the installed release (separate app data) |
| `pnpm dev:tauri:mock` | Launch the dev desktop app with mock semantic, sharing the release's app data |
| `pnpm dev:tauri:semantic:gemma` | Launch a local desktop with the optional Gemma development catalog |
| `pnpm test` | Run Rust, frontend, and script tests |
| `pnpm test:rust` | Run the Rust suite and doctests |
| `pnpm test:frontend` | Run Vitest |
| `pnpm lint` | Run Rust and frontend formatting and lint checks |
| `pnpm build` | Build the production Rust and frontend targets |
| `pnpm build:tauri` | Package the desktop application |
| `pnpm api:check` | Verify the OpenAPI document and generated client are current |

### Try EmbeddingGemma 2 on your own folder

Run `pnpm dev:tauri:semantic:gemma` from the repository root on macOS arm64
(the locally verified target; other platforms are not yet qualified). The command verifies the
pinned E5 and EmbeddingGemma 2 files, builds an optimized native Gemma worker,
and launches the development desktop with a **development-key-signed**, local
installation catalog. It needs about 1.5 GiB for the Gemma checkpoint plus
space for the catalog and installed copies; the UI discloses an 8 GiB RAM
estimate. The model download may require access to Google's gated Hugging Face
repository. To build the bundle without launching Tauri, run
`pnpm semantic:bundle:dev --gemma`.
On macOS arm64, `pnpm dev:tauri:semantic:gemma` (Metal is always on) compiles the
experimental image-only Metal path; the worker selects Metal automatically
when a device is available and falls back to CPU for unavailable devices or
mixed image/audio/video libraries. Audio and video are CPU-only.
EmbeddingGemma 2 has been available as an opt-in model since v0.6.0. Its five-gate
installed-app qualification is pending. See the
[original release and qualification notes](docs/evaluations/embeddinggemma-risk-accepted-release-2026-10-18.md).
E5 remains the default. On CPU-only machines, PDF page-image indexing is capped
and slow; PDF text remains indexed.

In the desktop, open **Settings → Semantic components**, choose **EmbeddingGemma
2 (optional)**, select 128/256/512/768 dimensions and the desired image, audio,
and video checkboxes, acknowledge the fresh index, then select **Accept and install**.
The signed offer loads automatically; individual artifact files are available under
**Technical details** if needed. Installation retains the existing E5 library and
activates the separately initialized Gemma library. Open the folder
you want to compare in a pane; in **Settings → Semantic library**, review its
inclusion and choose **Include and index folder**. Once indexing progresses,
search or Ask within the indexed folder. The selected embedding dimension is
locked for that Gemma library; image, audio, and video consent can be changed
later in Settings, with explicit confirmation before removing indexed data.
Existing E5 data is not deleted; no migration or representative quality result
is implied by this development bundle. Gemma is opt-in in the macOS, Linux
x86-64, and Windows x86-64 desktop packages. After v0.6.0 the Gemma macOS
package was universal until it was split per architecture; Intel Macs run it without
semantic search, as with the E5 build. Gemma does not replace the regular E5 build. Windows GPU behavior and CPU
performance have not been qualified; report issues with platform and hardware
details.
Standard desktop releases with semantic search enabled include the signed EmbeddingGemma 2
catalog. E5 stays the default. The desktop workflow verifies that the signed candidate covers
the tagged worker source. Run `pnpm run release:preflight` before tagging.

Included folders can be removed directly from **Settings → Semantic library**, even when
their sources are unavailable; confirm the displayed cleanup inventory to
remove their local index data without deleting original files. Moving, deleting,
or temporarily disconnecting an included root does not automatically purge its
index, so remove it explicitly if it should no longer appear in search.

To make scanned PDFs searchable, install OCRmyPDF 16.x or 17.x on the desktop,
then open **Settings → Make scanned PDFs searchable** and allow OCRmyPDF.
Procyon runs it only for reported PDFs you explicitly select, without replacing
the original PDF. The development launcher (including
`pnpm dev:tauri:semantic:ocr`) follows this Settings consent; its former
`--ocr` environment opt-in does not override it. If an installed OCRmyPDF is
not found, launch the desktop from a shell where `ocrmypdf` is on `PATH`.

### HTTP development

Run the server and frontend in separate terminals:

```bash
# Terminal 1
pnpm dev:server

# Terminal 2
pnpm dev:http
```

Vite proxies `/api/*` to `http://127.0.0.1:8787`, including the unbuffered SSE event stream.
Swagger UI is available at <http://127.0.0.1:8787/api/v1/docs>.

On Windows, the repository commands above work in PowerShell because environment variables are
set through `cross-env`.

### Terminal in the browser

> **Warning:** the terminal is remote code execution. Anyone who holds a session token has a shell
> on the server, with the rights of the user running `fm-server`. Accessible roots do not contain
> it.

`fm-server` serves the embedded terminal over a WebSocket, with the same session-token
authentication as the rest of the API. It is on by default only for a plain local server: loopback
bind, authentication enabled, no `--public-host`, `--cors-origin` or `--root`. Anything else
(including `pnpm dev:server`, which passes it) needs `--enable-terminal`
(`FM_SERVER_ENABLE_TERMINAL=true`, or `enableTerminal = true` in the config file). A reverse proxy
that rewrites `Host` to a loopback name makes a published server look local, so set `--public-host`
behind a proxy. A browser page from another origin is refused, unless listed in `--cors-origin`.

A shell keeps running when the browser tab closes, and opening the same folder again reattaches to
it, as in the desktop app. The server ends a shell that nobody watches after an hour without input
or output, keeps at most 32, and ends a device's shells when it is revoked. The browser terminal has no `#` assistant; that needs the desktop app.

### AI endpoints, and which hosts the server may reach

Chat, image generation and semantic features call the endpoint you pick in **Settings → LLM (AI)**.
Whether that endpoint may be called at all is decided by the host, not by Settings:

| Host | Endpoints it will call |
| --- | --- |
| Desktop (`pnpm dev:tauri`, packaged app) | Anything - a model on your own machine is the normal case |
| `fm-server` (browser host) | Only the hosts in `PROCYON_LLM_ALLOWED_HOSTS`, and never its own loopback unless opted in |

The restriction is there because `fm-server` can be a shared, network-reachable service: if
browser users could name any URL, they would have been handed a proxy into the machine that runs
the server. Two things are called *local* and they are not the same thing: a private LAN address
counts as local for **consent** (no cloud prompt), while the **host policy** counts only
`localhost`, `127.0.0.0/8` and `::1` as loopback.

When the policy refuses, no request leaves the process. Settings → **Test endpoint** reports
`policyDenied`, and the image generation pane says the server is not allowed to reach that endpoint.

On first launch with no AI endpoint configured, Procyon looks for Ollama, LM Studio and, on
macOS, oMLX. **Settings → LLM (AI) → Detect local servers** repeats the check. Each check requests
the model list from a preset loopback address. In the browser, the addresses belong to the computer
running `fm-server`. Enable loopback access there for discovery and local model use.

A single-user server may legitimately run its models on the same machine. Opt into that explicitly:

```bash
# Terminal 1 - development server, model served by e.g. mlx-serve on this machine
PROCYON_LLM_ALLOW_LOOPBACK=1 pnpm dev:server

# Production server
PROCYON_LLM_ALLOW_LOOPBACK=1 PROCYON_LLM_ALLOWED_HOSTS=api.example.com fm-server
```

Accepted values are `1`, `true`, `yes` and `on`; anything else - an empty value included - leaves
the branch closed. The server says so at startup with a warning notification
(`llmLoopbackAllowed`), because the switch removes the one thing that normally shields the server's
own localhost from whoever can reach the API: every user of that server can then make it contact
whatever is listening on itself. Do not set it on a server others can reach.

In PowerShell, set the variable in the session first: `$env:PROCYON_LLM_ALLOW_LOOPBACK = 1`.

To keep the shield and still use a local model, serve it on the machine's LAN address and allow
that address instead:

```bash
PROCYON_LLM_ALLOWED_HOSTS=192.168.1.20 fm-server
# and point the endpoint in Settings at http://192.168.1.20:11234
```

## Performance

Measured timings, the method and what is still unmeasured: [docs/benchmarks.md](docs/benchmarks.md).

## Keyboard essentials

Procyon uses **Cmd** as the primary modifier on macOS and **Ctrl** on Windows and Linux.

| Action | Shortcut |
| --- | --- |
| View / edit | `F3` / `F4` |
| Copy / move | `F5` / `F6` |
| New folder | `F7` |
| Trash | `F8` or `Delete` |
| Rename | `F2` |
| Command palette | `Cmd/Ctrl+P` |
| Edit location path | `Cmd/Ctrl+L` or double-click the breadcrumb |
| Quick filter | `Cmd/Ctrl+F` |
| Find files | `Option/Alt+F7` |
| Toggle directory tree | `Option/Alt+F10` |
| Disk usage | `Cmd/Ctrl+Shift+L` |
| Embedded terminal | `Ctrl+Backtick` or `F12` |
| Shortcut reference | `F1` |

The quick filter matches plain text anywhere in a name. Use `*` and `?` for a glob that must match
the whole name, and `;` to combine masks, such as `*.jpg;*.png`. Press `Esc` or the clear button to
remove the filter. While the filter box has focus, `Cmd/Ctrl+C` and `Cmd/Ctrl+X` copy or cut the
selected files when no filter text is selected.

The sliders button in the filter box opens an advanced filter: name or glob, type (files, folders,
symlinks), minimum and maximum size (such as `10 MB`), modified within or more than N days ago,
hidden state, and executable status. Active criteria show as chips with a one-click clear. Filters
apply to the loaded entries of the current folder only (further pages are not fetched, and the
panel says so); criteria a provider cannot answer (missing size or modified time) are explained
rather than ignored. "Executable" is judged by file extension because listings carry no permission
bits. Save the current criteria under a unique name, then load, rename, or delete it from either
pane; saved filters persist in the settings file.

The location editor accepts absolute paths, `~` or `~/...` for your home folder, and a file path
(which opens its folder). Pasted paths are cleaned up: surrounding whitespace, backticks or code
fences, and single or double quotes are removed, and a Markdown-escaped `\~` is read as `~`.

Disk usage scans the active directory in a transient tab in the other pane. Selecting a
treemap folder opens it in the original pane while zooming the treemap; selecting a file
reveals it in its parent directory there. Closing the treemap tab restores the other pane's
previous tab.

Directory-tree folders can be dragged onto another tree folder, a pane directory, or a tab;
table entries can also be dropped onto tree folders. A valid target is outlined. Drops move by
default; hold Command or Option on macOS, or Control on Windows/Linux, to copy instead. The
ordinary operation confirmation and conflict handling still apply. Use Cut/Copy and Paste for
the keyboard equivalent.

Resting a drag on a folder, tab or path segment for 700 ms opens it (Settings, 0 turns this off);
ending the drag without a drop goes back. Lists scroll when a drag is near their top or bottom edge.
Tabs, path segments and favourites accept drops like folder rows. In the browser app, dropping text
creates a `.txt` file and dropping a link creates a `.webloc`, `.url` or `.desktop` file; hold
Alt/Option to download a link that points at a file. The desktop app does not receive text or link
drops yet.

In the desktop app, `Cmd/Ctrl+C` and `Cmd/Ctrl+X` on local files also put them on the system
clipboard, so they can be pasted in Finder, Explorer or a Linux file manager (best effort, X11).
A cut is offered to other applications as a copy; only Procyon's own paste moves the files.
Remote or archive entries stay on Procyon's internal clipboard and are never downloaded. Files
copied in the system file manager can be pasted into a pane with `Cmd/Ctrl+V`, which runs a
normal copy job with the usual conflict handling. The browser host cannot access file references
on the system clipboard, so there copy and paste work within Procyon only.

The in-app `F1` reference is the authoritative list. Browser-reserved shortcuts may only be
available in the desktop app. The
[Total Commander parity audit](TASKS/0128-total-commander-shortcuts-quick-wins.md) records design
decisions and intentionally unsupported bindings.

## Synchronization profiles

Run the **Synchronization profiles…** action (command palette) to keep named folder pairs. A profile
stores two provider-neutral roots (local or remote, never credentials), the direction (two-way
newer-wins, or mirror either way), how to compare, include and exclude patterns (`*`, `**`, `?`;
exclusions win), whether to include hidden files, and the conflict default for files that already
exist. Create, edit, duplicate, delete, and run profiles from the dialog; "Use left/right pane
folder" fills a root from the open panes.

Running a profile always starts a fresh comparison of both roots and shows the usual sync-plan
review first; nothing changes until you press Apply. An unreachable root or missing connection, a
destination that became read-only, a comparison that times out, and a plan older than 15 minutes
(or no longer held by the backend) each stop with a message that names the side and the next step.
The last run is saved on the profile. Profiles are stored in the settings file.

An optional schedule (every 5 minutes to 7 days) is off until you enable it. It only runs while
Procyon is open, prepares an inspectable plan, and by default waits for you to review it. The
alternative policy applies only copies of entries missing on the other side; overwrites and
deletions always wait for you.

## Collection basket

Select entries in any folder, tab, or provider and use the shopping-basket toolbar button to add
them. Open the basket with the adjacent toolbar button; it appears as a tab in the active pane.
While that tab is visible, **F5** or **Add to basket** collects the selection from the directory
pane (including when the basket pane has focus). When the basket is closed, F5 is Copy as usual.
Adding an entry again updates its reference rather than duplicating it. The basket does not cut
files or replace the clipboard. The workspace basket is saved locally and its references are
checked when opened and again before every action. Its status bar shows file and folder counts,
the size of available files and recursively measured folders, the checked subset, and unavailable
references. Folder sizes are calculated when the basket opens (and when a folder is added); until
then the displayed size is a partial total.

Check individual entries or use the icon buttons (with localized tooltips) to **Select all** before
running an action. The clipboard buttons copy checked, available filenames or full paths as
newline-separated text without changing the basket. **Deselect all** leaves the collection intact;
**Empty basket** removes its references.
The Name/Location divider can be dragged or adjusted with arrow keys. Copy, move, and archive target the
directory in the other pane; checksums and delete use their existing flows. Actions are unavailable
when nothing is checked, and Copy and Move show the normal operation confirmation before starting.
Folders can be collected: adding a folder removes any already collected children, while adding an
item inside an already collected folder is blocked. Removed children's checkmarks are cleared; the
new folder is not checked automatically. Overlapping entries restored from older baskets cannot
be acted on together until one is removed.
Unavailable entries are excluded from actions. The basket survives navigation and restarts.
For remote providers with path-based identities, the recheck also compares known size and
modification time; a replacement with identical metadata cannot be distinguished.

## Cryptomator vaults

Show a folder in a pane and run **Cryptomator vault…** from the command palette: it unlocks the
vault the folder is or lies in (format 8, a `vault.cryptomator` file), or creates one there. A new
vault needs an empty folder; otherwise it gets a new folder inside. Known vault folders have their
own icon. An empty folder under the cursor is where a new one is made. The
cleartext then browses, views, edits, copies and searches like any folder, on any location
(local, SFTP, WebDAV, OneDrive, ...); only ciphertext is stored.

- Creating shows a recovery key once. It sets a new passphrase if you forget yours, and only
  Procyon accepts it (it is not Cryptomator's word-list format). The same screen can keep a copy in
  your own Procyon vault, creating that one if needed.
- The assistant, semantic indexing and the other AI features cannot read inside a vault, unlocked
  or not. Text you copy out of a vault into a chat yourself is still sent.
- **Remember on this device** keeps the unwrapped keys, never the passphrase, in the system
  credential store.
- Entering a vault's folder opens the vault: its files when unlocked, otherwise the passphrase
  prompt. `..` at the vault's top leads back to the folder holding it. A tab already on that folder
  at start-up still lists the encrypted files until it is entered again.
- Right-clicking on or inside a vault folder offers **Lock vault** or **Unlock vault…**.
- **Remember on this device** keeps the vault's keys in the system keystore, so the prompt offers
  **Unlock with keystore** (or Enter on the empty field). Cryptomator opens a vault made here by
  choosing its `vault.cryptomator` file.
- A vault locks from the same command, after 15 idle minutes (configurable there) and after sleep.
- Deleting inside a vault is permanent (no trash), folders do not refresh by themselves, and an
  archive inside a vault cannot be opened.
- `fm-server` takes passphrases over loopback or TLS only, for folders inside its accessible roots.

## Vault

**Open vault** in the command palette keeps logins for computers and websites, authenticator
codes with their recovery codes, private notes, Wi-Fi passwords, API and SSH keys, licences,
payment cards and identity documents. It is one TOML document, encrypted as a whole with a master
password in the [`age`](https://age-encryption.org) format, so `age -d vault.toml.age` reads it
without Procyon. A forgotten master password cannot be recovered.

- A sidebar groups the items, with counts: All, Logins, Codes (every item with an authenticator
  code or recovery codes), Wi-Fi, Keys & licences, Cards & IDs and Notes.
- To put it on the window toolbar or sidebar, add **Open vault** (a padlock) in Settings →
  Appearance → Toolbar and sidebar. `.age` files show a padlock in the file list.
- Secrets stay hidden until shown; a copied secret leaves the clipboard after 30 seconds. A
  clipboard history tool may still keep it (the desktop app asks macOS and Windows tools not to).
- The vault locks after 5 idle minutes (configurable, time asleep included) and when the app
  quits. A form you have not saved is lost when it locks.
- Each save keeps the previous version beside the file (`.bak`). A file changed elsewhere, for
  example by a sync client, is not overwritten: reload it first.
- `fm-server` serves the vault over loopback or TLS only, and only for a file inside its
  accessible roots. Behind a reverse proxy, let the proxy terminate TLS.
- A website login's address opens in your default browser with one click.
- **Lock** is beside **Close**. The vault's **Settings** entry holds the rest:
- **Change password** re-encrypts the file and its `.bak`. Synced or backed-up copies still open
  with the old password.
- **Unlock with Touch ID** (macOS desktop app, off by default) keeps the master password in your
  login Keychain. Procyon asks for Touch ID or your login password before it reads it; macOS itself
  only keeps other programs from reading the entry without your leave. Keep knowing the password:
  the file opens elsewhere only with it.
- **Import** reads a password CSV from Chrome, Edge, Firefox or Apple Passwords, git's
  `.git-credentials`, `otpauth://` links, Google Authenticator `otpauth-migration://` links, and
  unencrypted Aegis or 2FAS exports, picked with the system's file window. It shows what it will add first; what is already there is
  skipped. These files hold your secrets in plain text, so delete them afterwards.

## Notes

Notes are plain Markdown files in one folder you choose, so Obsidian or any editor can open the
same folder. Open **Set up notes…** from the command palette (or Settings → Files & operations →
Notes). Setup suggests `Procyon Notes` in your Documents folder on the desktop; a server suggests
nothing, and its notes folder must lie inside the server's accessible roots. When semantic search
is installed, setup can also include the folder in it; you confirm what is indexed in the same
dialog.

In the desktop terminal, **Save as note** in the assistant bar (or **Save terminal session as
note** in the command palette) turns the assistant conversation and the finished commands into a
runbook draft: title, tags, steps with the commands that worked, how to verify, and pitfalls from
failed commands. Secrets are redacted before the model sees the session and again in the draft;
the review shows how many values were replaced. Nothing is written until you save: a new note is
created by the normal create-file operation, so an existing file is never replaced without asking.

The terminal assistant searches your notes before answering how-to questions (semantically when
the folder is indexed, by text otherwise) and can propose a new note or an update, which you review
as a diff before saving.

### Skills

The terminal assistant also knows Agent Skills: `SKILL.md` folders under `~/.claude/skills` and
`~/.agents/skills`, and under `.claude/skills` / `.agents/skills` in the working folder up to the
nearest git root. Its prompt lists their names and descriptions (at most 40, capped in size, the
best matches for your question first) and it loads one on demand with `read_skill`, or a file in
its folder with `read_skill_file`. Scripts in a skill are never run; a command a skill suggests
only reaches your terminal as a proposal you approve. Your notes count as skills too: the notes
that match your question appear in the same list, marked `note`, and new captures get a
`description: Use when …` line. Project skills win over user skills, and both win over notes.

### Terminal assistant sessions and commands

A terminal tab's assistant session starts in the folder of its first `#` question and treats it as
the trusted root of the project: while the shell stays inside it, the tools, `@` mentions, skills
and instructions use that root. `@` with Tab completes paths anywhere under it (`@main` finds
`src/deep/main.rs`); the listing is cached and read again after a command ran or the assistant
answered, so new files show up. `# /` with Tab completes skill names (folder skills and notes) and
these commands:

| Command | What it does |
| --- | --- |
| `/<skill> question` | Asks with that skill's instructions loaded up front |
| `/new` | Starts a new session rooted at the current folder |
| `/clear` | Forgets the conversation, keeps the root |
| `/compact` | Replaces the conversation by a summary the model writes |
| `/model`, `/model <n\|name>` | Lists the chat models of your endpoints, or switches the chat role to one |
| `/help` | Lists the commands |

The chat uses the same tools: switch on "Let the assistant look things up" in a chat tab and the
model may list, read and search the other pane's folder, your notes and skills, and propose a note
for review. It cannot write or run anything. What it reads goes to the chat endpoint, so the switch
is off by default and a cloud endpoint still needs your consent first.

Both assistants run on the `sendril-agent` crate, a small agent harness with no Procyon dependencies:
a tool is one Rust type with typed arguments (its JSON Schema is derived), the registry generates
either the text-protocol prompt or the native tool list, and one turn loop runs the calls (the
read-only ones of a reply side by side) until the model answers or a tool needs you. A model that
calls tools natively gets each call and its result as structured tool messages; others get the
text protocol. Skill headers are cached between requests and read again only when a `SKILL.md`
changes. Both assistants also follow the project's `AGENTS.md` and `CLAUDE.md` files (from the
git root down to the working folder, plus `~/.claude/CLAUDE.md` on the desktop). In an SSH
terminal only the remote working folder's own skill folders and instruction files are read,
through the connection, alongside your local ones.

## Moving settings and portable mode

"Export and import settings…" (command palette) writes the chosen sections into one zip in the
current folder, without passwords or tokens. Select such a zip and run it again to preview and
merge or replace per section; imported MCP servers and automation rules arrive switched off.
A backup of the settings is kept before a migration and at most daily when they change (last ten).

For portable mode, put a file named `portable` next to the program (or next to `Procyon.app`), or
start it with `--data-dir <folder>`. Settings, caches, logs and the semantic data live there.
Credentials are not saved unless `FM_CREDENTIALS_PASSPHRASE` or `FM_CREDENTIALS_KEY_FILE` is set.
The desktop shell's window state and web view data still use the user profile.
On macOS and Linux `fm-server` takes `FM_CREDENTIALS_PASSPHRASE` out of its environment at startup,
so the shells and programs it starts cannot read it there.

On Linux, saved passwords go to the Secret Service (GNOME Keyring, KWallet or KeePassXC). Where
there is none, Procyon encrypts them with a key it creates in `credentials.key` in its data folder,
readable by you alone: anything that can read your files can read them. A server can do better and
take the file key from systemd, which keeps it encrypted to the machine's TPM or
host key and hands it to the service. The programs
Procyon starts run as the same user and could read it there too:

```bash
head -c 32 /dev/urandom | base64 | sudo systemd-creds encrypt --name=procyon-credentials-key - /etc/credstore.encrypted/procyon
```

```ini
[Service]
LoadCredentialEncrypted=procyon-credentials-key:/etc/credstore.encrypted/procyon
```

## File name index

Settings → Files & operations → File name index: add the folders open in your panes and Procyon keeps its own list of their
file names (never contents), so name searches there also find what Spotlight or Windows Search
skip. It is off until you choose a folder. Dependency and cache folders (`node_modules`, `.git`,
`vendor`, …) are left out, so such a search does not find files inside them. Other drives mounted inside the folder and cloud-only folders are not listed; a
search covering such a drive or cloud folder walks the disk as before. On Linux, a folder with
more subfolders than the system allows to be watched is not indexed.

On Windows there is also an optional service that lists whole NTFS volumes, hard links included
(built from source with `cargo build --release -p fm-name-service`; not in the installers, and not
yet tried on a real machine). From an elevated prompt, `fm-name-service install` sets it up for
your account and `fm-name-service uninstall` removes it.

## Architecture

```text
Mithril frontend
    |
    +-- mock client
    +-- generated HTTP client + SSE
    +-- Tauri commands + channels
                |
        FileManagerClient
                |
       fm-application services
                |
    VFS providers + operation engine
```

The frontend depends only on `FileManagerClient`. Axum and Tauri remain thin adapters around the
same application services, while filesystem access stays behind provider-neutral VFS traits.

| Path | Responsibility |
| --- | --- |
| `apps/fm-server` | Axum API and SSE host |
| `apps/fm-desktop` | Tauri desktop shell |
| `crates/fm-application` | Host-facing capability services |
| `crates/fm-operations` | Job scheduling, progress, cancellation, and conflicts |
| `crates/fm-vfs-*` | Local and remote filesystem providers |
| `crates/fm-semantic-*` | Optional semantic worker, conversion, and library services |
| `frontend` | Shared Mithril and TypeScript interface |
| `plugins` | Bundled Lua, JavaScript action, SPA panel, and icon-theme plugins |
| `docs` | Architecture, security, and design decisions |
| `TASKS` | Detailed implementation contracts and status |

Do not hand-edit generated files under `frontend/src/api`, `frontend/openapi/openapi.json`, or the
Rust protobuf output. Use `pnpm api:export` and `pnpm api:generate` for HTTP artifacts.

## Installation

Download packaged builds from [GitHub Releases](https://github.com/erikvullings/procyon/releases).
macOS and x86_64 Linux users can also install through Homebrew:

```bash
brew install --cask erikvullings/tap/procyon
```

Windows packages are published to Chocolatey after community moderation:

```powershell
choco install procyon
```

macOS releases are signed and notarized. Windows releases are currently unsigned and can trigger a
Microsoft Defender SmartScreen warning. Desktop builds verify signed update artifacts before
installation. Automatic checks can be disabled in Settings; checks never download, install, or
restart without user confirmation, and a manual **Check now** action remains available.
The v0.6.0 opt-in Gemma macOS package is Apple Silicon (arm64) only. Later
releases have one macOS package for Apple Silicon and one for Intel: Intel Macs run
Procyon and receive updates, but semantic search is unavailable on them. Gemma is also available in the
Linux x86-64 and Windows x86-64 installers. All builds use the
`updater-latest` channel unless beta releases are enabled. The stable Homebrew cask and
Chocolatey package use the regular desktop release assets. E5 remains the default.
Five-gate qualification is pending for the opt-in model, including resource ceilings,
CPU fallback, Windows GPU behavior, cross-host citation parity, and upgrade and rollback.

## Desktop releases

The workspace version in `Cargo.toml` is the source for desktop tags named `v<version>`.
`.github/workflows/release-desktop.yml` builds the Developer ID Application-signed and notarized
macOS DMGs (`_aarch64` for Apple Silicon, `_x64` for Intel), unsigned Windows MSI/NSIS
installers and Linux `.deb` and AppImage packages.

Releases move through two channels. A pushed `v<version>` tag is built as a **beta**: it is
published as a GitHub pre-release titled "(beta)" and offered only through the `updater-beta`
update channel, to installs that enabled **Settings → Updates → Also check for beta releases**. It
does not touch Homebrew or Chocolatey (which has human reviewers). After smoke-testing the beta,
approve it by running the **Promote desktop release** workflow with the tag: it publishes the very
assets that were tested to `updater-latest` (and `updater-beta`), updates Homebrew, and submits
Chocolatey, without rebuilding. To skip the beta step, run `release-desktop.yml` manually for an
existing tag that contains the current release scripts with `channel: stable`. Stable builds poll `updater-latest`; beta builds poll
`updater-beta`, which also receives every stable release so beta users never lag behind.
Release notes and a manual smoke pass are required before promoting a beta. Protected release
configuration includes `APPLE_CERTIFICATE`, `APPLE_API_KEY_P8`, `HOMEBREW_TAP_TOKEN`, and
`CHOCOLATEY_API_KEY`. Updater bundles are independently signed on every platform with
`TAURI_SIGNING_PRIVATE_KEY` and its optional `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`; the public key
is compiled into the desktop app. The release workflow publishes versioned signed artifacts and
atomically replaces the `latest.json` asset on the managed `updater-latest` (stable) and
`updater-beta` prereleases. Every build, including Gemma release modes, polls one of those two.
Builds up to v0.6.0
polled retired `updater-gemma*` channels, so the workflow also refreshes any of those that still exist
until existing installs have moved to an `updater-latest` build.

Optional semantic workers, native runtimes, models, and signed catalogs use the independent
`.github/workflows/release-semantic-components.yml` flow and immutable `semantic-v*` releases.
Qualification emits a reviewed fingerprint lock; publication reuses the exact retained artifacts.
Desktop releases only fetch catalogs named by that lock, so semantic component failures do not
block base application packaging and application failures do not rebuild component assets.
The separately opt-in `qualify_pdf_vision` input runs a read-only installed Gemma worker test on
an eight-page deterministic synthetic scan when paired with `qualify_installed_gemma` and an exact
retained signed candidate. It runs on all four worker targets, reports per-page throughput and
measured worker peaks, and cannot publish a release; its candidate-bound report explicitly remains
**no-go** without host/VFS, resource-ceiling, fallback, and quality evidence.
The five-gate-qualified Gemma publication check separately requires reviewed four-target
installed PDF evidence from a successful exact-source qualification run; merely adding signed
PDFium payloads or a worker-only synthetic report cannot satisfy that gate. The regular
opt-in path verifies the signed candidate and records the model’s outstanding qualification limits.
The read-only PDF qualification also runs a separate one-page enrolled-host smoke through
the installed worker, replaces that synthetic file with a two-page scan, and checks that
the edited source's two page citations replace the old generation before checking deletion.
That smoke is not full-scan current-content coverage or release approval.
A distinct read-only `qualify_pdf_host_sample` workflow input runs the same
eight-page synthetic scan through the enrolled host, then replaces it with a
two-page scan and verifies current page citations and deletion. Its report
includes per-page throughput and sampled host/worker RSS; it does not claim a
hard peak or temporary-disk ceiling. A previous full 354-page scan remains
supplementary macOS evidence; full-scan CPU throughput is documented as a
known limitation, not a release gate. Anonymous temporary-disk peak,
cross-host navigation, fallback, rollback, and release resource ceilings
remain unqualified, so these reports do not approve a release.

## CI

Pull requests run formatting, lint, tests, architecture checks, and unsigned desktop package
smoke tests through `.github/workflows/ci.yml`. A push to `main` reuses the pull-request result
when its tree is identical to the tree a fully green pull-request run tested (for example an
up-to-date squash merge); otherwise it runs the full suite. Release workflows run only from their
documented tag or manual qualification boundaries and always sign and notarize from source.

## Project status

Procyon is under active development. Native SMB and external remote-desktop launch remain planned;
provider, platform, and milestone status is tracked in:

- [Roadmap](ROADMAP.md)
- [Task index](TASKS/README.md)
- [Full specification](file-manager-coding-agent-spec.md)

Architecture and operational references:

- [Architecture overview](docs/architecture/overview.md)
- [Architecture decisions](docs/decisions/)
- [Server-mode security](docs/architecture/security.md)
- [Plugin API](docs/plugin-api/README.md)
- [Installing your own JavaScript plugins](docs/plugin-api/README.md#installing-your-own-javascript-plugin)
- [Semantic operations](docs/semantic-operations.md)
- [Semantic threat model](docs/semantic-threat-model.md)

## Contributing

Before changing an area, read its matching file in `TASKS/`; it defines the contract and module
boundaries, not only the implementation history. Keep browser and desktop behavior equivalent,
route mutations through the operation engine, and preserve the VFS abstraction.

Before opening a pull request:

```bash
pnpm lint
pnpm test
```

<details>
<summary><strong>macOS mounted-volume permissions</strong></summary>

If an external drive reports `Unable to show. Denied permissions`, macOS privacy controls may be
blocking removable-volume access even when Finder can open it.

1. Open **System Settings > Privacy & Security > Full Disk Access**.
2. Add **Procyon.app** and enable access.
3. Fully quit Procyon with `Cmd+Q`, then reopen it.

Some macOS versions expose a separate **Removable Volumes** permission in the same settings area.

</details>

## License

See [LICENSE](LICENSE).
