# Safety model

The model is untrusted, and so is everything it reads.

## Before a call runs

1. **Arguments** must fit the tool's schema.
2. **Paths** go through the host's `FileTools::footprint_path`: outside the working folder and
   credential folders (`.ssh`, cloud credentials, ...) are refused, symlinks are not followed.
3. **The permission `Policy`** decides: a `PermissionMode` (`Plan` read-only, `Ask`, `AcceptEdits`,
   `Auto`) plus allow/ask/deny rules (`deny` wins over `ask` over `allow`). Tools from outside the
   app (MCP) never run in `Auto` without asking. A call that needs a yes goes to the host's
   `PermissionGate`; with no gate it does not run.
4. **Commands** (`exec`) are classified by one Rust classifier, `command_effects`: reads versus
   writes, deleting, escalating, leaving the folder, network. Code it cannot read safely is
   *unknown*, which asks. A host `CommandRunner` can run them in an OS sandbox (Seatbelt on macOS,
   bubblewrap on Linux where it is installed; Landlock is not implemented, and Windows has no
   sandbox, so there commands run as the person and the approval card says so); a command the
   classifier finds harmless in the sandbox may run without asking, when the person turned that on
   (`agentPermissions.sandboxedAuto`, off by default). Commands run sandboxed by default wherever a
   mechanism exists; `PROCYON_COMMAND_SANDBOX=off` turns that off. Without a runner `exec` does not exist.
   The mechanism is the public `sendril_agent::os_sandbox` module, shared by Procyon and the `sendril`
   CLI. The CLI sandboxes `--allow-exec` by default, refuses it where there is no mechanism, and has
   `--unsandboxed` as the explicit opt-out; a call that asks for the network or to leave the sandbox is
   asked about, and refused under `--auto-approve`.
5. **Deleting files**: `apply_patch` can delete (`*** Delete File:`) through `FileChanges::delete`.
   The host decides which files: the reference host takes only small text files inside the
   folder, never a link or a folder, and asks every time (no session grant, no learned rule; a
   permission mode or rule may still pre-approve the call). The checkpoint keeps the text, so a
   rewind brings the file back.
6. **Concurrency**: each call declares a `Footprint` (what it reads and changes). Calls whose
   footprints conflict never run together, so two edits of one file cannot interleave.

## What the model sees

- Tool results are bounded, then filtered (`ResultFilter`; `redact_secrets` removes keys and
  tokens). Results from MCP servers, web pages and search are marked untrusted in the prompt.
- Web fetches and searches refuse URLs and queries that contain a secret.
- `run_code` (opt-in, feature `run-code`) runs a script in QuickJS with no file, network or process
  access; every `tool()` call it makes is judged like a direct one and only read-only tools run.

## What is recorded

`TrajectoryRecorder` writes JSON lines or an ATIF document: model calls with usage, tool calls with
outcomes, approvals, changed files. Cassettes hold the exchange but no keys, headers or endpoints,
and refuse to be written when `redact_secrets` would remove something. Checkpoints keep what each
turn changed, deletions included, so the person can rewind.

## Not covered

No sandbox on Windows (reported, not faked); the classifier is a heuristic by design; the model can
still write wrong code the person approves.
