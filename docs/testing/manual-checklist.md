# Manual test checklist (v0.8.0 betas)

Things added since v0.7.0 that no automated test has proven in a real app, collected from the
`Agent Notes` in `TASKS/`. The number in brackets is the task: read it when a step fails.

Tick a box when it passes. When it fails, note the OS and what you saw under the item.

## Before you start

- Install the `v0.8.0-20` beta (Settings → Updates → **Also check for beta releases**). Do not test with `pnpm dev:*`,
  except where a step says so.
- Make a scratch folder. Never use real files for copy, delete, encrypt or rename steps.

  ```bash
  mkdir -p ~/procyon-test/{src,dst,notes,vault} && cd ~/procyon-test && for i in $(seq 1 500); do echo $i > src/f$i.txt; done
  ```

- Have ready: a few photos (HEIC, RAW + JPEG pair, one with GPS), a PDF, a protected PDF, an MP3
  album, a short MKV with subtitles, a ZIP.
- Start actions from the command palette unless a step says otherwise.

## 1. New in this beta

### Toolbox and clipboard [0567, 0568]
- [ ] Open **Toolbox**. The breadcrumb `Toolbox / <tool>` switches between all tools.
- [ ] Clipboard tool shows what is on the clipboard now, including text copied in another app.
- [ ] Copy three texts, more than 5 s apart, while Procyon is in the background. All three appear in history.
- [ ] Copy an image (screenshot to clipboard). It shows, and can be saved as a file.
- [ ] Copy a password from your password manager. It does **not** appear.
- [ ] Clear history empties the list. Quit and restart: history is empty.
- [ ] Save an entry as a file and as a note.
- [ ] Generate a password, copy it: it does not show up in history.
- [ ] Leave it running for an hour: no noticeable CPU use or memory growth.

### Calculator [0570]
- [ ] In the command palette type `= 12 km in miles`, `= 5 GB / 20 MB/s`, `= 2^10`. Results appear, Enter copies.
- [ ] Type nonsense after `=`. The app stays responsive.

### Favicon [0569]
- [ ] Right-click a PNG or SVG → **Convert to favicon…**. The chosen folder gets the icon set and it opens in a browser tab.

### Notes view [0571, 0531]
- [ ] Set the notes folder to a copy of real notes. The list shows them, newest first; search finds text.
- [ ] Edit a note, switch to another, come back: the edit is saved.
- [ ] Change the same note in another editor, then type in Procyon: you are warned, nothing is lost.
- [ ] Type, then close the tab at once; type, then quit at once. The text survives both.
- [ ] Preview, backlinks and `../` links work. (Relative images are a known gap.)
- [ ] Rename a note with links to it: links are updated, one undo restores everything.
- [ ] Set a quick-capture shortcut, press it from another app, type, Enter. The line is in today's note.
- [ ] Paste a screenshot into a note: saved under `attachments/` and linked.

## 2. Files and transfers

- [ ] Copy `src` (500 files) to `dst`: progress moves, pause and cancel work [0492, 0563].
- [ ] Copy one file of several GB: progress moves inside the file, pause and resume work [0492].
- [ ] Copy local → SFTP and back: modification times kept, report says how files were verified [0494, 0495].
- [ ] Upload a large file to a real SFTP server, compare checksums afterwards [0504].
- [ ] Copy to a real WebDAV/Nextcloud server and an FTPS server [0508].
- [ ] Conflict dialog: try each choice once [0510].
- [ ] Split and multi-volume archives: create, open, extract [0448, 0498].
- [ ] Browse a ZIP on a remote server without downloading it [0499].
- [ ] Drag to a folder row, tab and breadcrumb; hover to spring open; auto-scroll at the edges [0528].
- [ ] Drag to and from Finder, with and without modifier keys: copy versus move is right [0062].
- [ ] Drop selected text and a browser link into a folder: a file is made [0528].
- [ ] `pnpm dev:http` in Safari and Firefox: upload by picker and by dragging a folder, download, pause [0527].

## 3. Cloud (OneDrive / iCloud), use throwaway files [0164, 0444, 0454, 0507]

- [ ] Online-only file is marked as such; **Free Up Space** and download work.
- [ ] Searching, indexing and thumbnails do not download online-only files.
- [ ] Server-side copy, a shared folder, another drive, share link, versions.
- [ ] On a phone hotspot, background downloads do not run.

## 4. Search and name index

- [ ] Build the file name index for a large folder; search is near instant; a new file shows up [0564].
- [ ] Search with ignore rules on; search inside an archive; search a remote location [0523].
- [ ] Find similar files, and the disk-cleanup report [0306, 0308].
- [ ] Disk usage: a local and a remote folder, then history after a change [0516].
- [ ] Directory tree on a folder with thousands of children updates live [0517].
- [ ] Open a folder with 50,000 files, then delete many: no long freeze [0259].

## 5. Viewer and editor

- [ ] HEIC, TIFF, RAW open in the viewer; copy image to clipboard [0502].
- [ ] MKV with subtitles plays and seeks, local and over SFTP [0519].
- [ ] Audio with autoplay on: F3, next file, F3. Only one plays.
- [ ] Open a font, `.eml`, `.ics`, `.ipynb`, 3D model, certificate, `.app`/`.exe`, Outlook mail [0520].
- [ ] A Windows-1252 and a UTF-16 text file: save keeps the encoding [0503].
- [ ] Editor: bracket matching, folding, multiple cursors, a 64 MB file [0512].
- [ ] Compare two files and merge a hunk; compare images [0513].
- [ ] Gallery lightbox with keyboard and trackpad; macOS Quick Look [0311].
- [ ] Previous versions against a Time Machine backup [0534].

## 6. Photos, maps, media

- [ ] Justified Photos view on a large real folder [0450].
- [ ] Rate and flag, compare side by side, RAW+JPEG as one; check the XMP in Lightroom if you have it [0518].
- [ ] Timeline view on photos with real dates [0313].
- [ ] Open GeoPackage and Shapefile from QGIS; place search (sends a request to Photon) [0532].
- [ ] Images: resize, convert, rotate, strip metadata, with camera HEIC and AVIF [0536].
- [ ] PDF tools: merge, split, reorder, rotate, images to PDF; open a protected PDF [0537].
- [ ] Audio tags: batch edit, choose and extract cover; check in another player [0538].
- [ ] Music folder view shows album covers [0346].
- [ ] Compress comics from the context menu [0562].
- [ ] Color tags and their virtual folders [0330].

## 7. Secrets and sharing

- [ ] Cryptomator vault: create, unlock, add files, lock by hand, by idle timeout and by sleep; panes inside close. Open it in Cryptomator [0535].
- [ ] Vault for logins: add a login and an authenticator code, check the code against your phone [0555, 0556].
- [ ] Unlock with Touch ID [0557].
- [ ] Import a real export from your password manager, then delete the export file [0558].
- [ ] Share by QR code, scan with a phone; share link [0539].
- [ ] Send to another computer, both directions, between two machines [0453].

## 8. Terminal, assistant and agent (needs a real model)

- [ ] Run [terminal-assistant-manual.md](terminal-assistant-manual.md) [0336].
- [ ] Terminal: scrollback search, links, wide characters, your real prompt theme [0515].
- [ ] Ask the assistant to summarise a long document, edit a file, and fetch a web page; approvals explain the command [0345, 0350, 0352, 0363, 0364].
- [ ] `@` file mentions, `/` commands, over SSH too [0342, 0343].
- [ ] Chat: history, fork, thinking effort [0359, 0361].
- [ ] Add one real MCP server and use a tool from it [0470].
- [ ] One vendor endpoint (Anthropic, OpenAI or Gemini): tool calls work [0466].
- [ ] `sendril chat`: line editing, history, Ctrl-C; `sendril run` with piped input [0545, 0547].

## 9. Knowledge and semantic (optional components)

- [ ] Enrol a folder, reinstall the model, restart mid-index: it resumes [0417].
- [ ] Enrol a large JSONL file with field mapping; keep-for-display fields show [0455, 0457, 0477].
- [ ] Import a real thesaurus (for example EuroVoc), label, cluster, open the analysis views, export a case file [0456, 0481, 0483, 0484, 0485].
- [ ] Verify concept hits with a real model [0479, 0482].

## 10. Settings, integration, accessibility

- [ ] Export settings, import on a clean profile; automation rules and MCP servers arrive disabled [0525].
- [ ] Switch named and custom themes, export and import one [0372, 0511].
- [ ] Customise toolbar and sidebar [0332].
- [ ] Switch git branch, pull and push with your credentials; diff, stage, commit, discard [0331, 0526].
- [ ] `procyon <path>`, the Services entry and a `procyon://` link with the installed app [0540].
- [ ] Network discovery, only if the Network section offers it (the notes list it as partly built) [0541].
- [ ] VoiceOver: browse, select, copy with conflict, rename, search, settings; focus returns after dialogs [0066, 0530].

## 11. Windows only

- [ ] Copy with pause and cancel, timestamps and streams kept [0492, 0494].
- [ ] Cloud file attributes on a real OneDrive file; metered connection blocks downloads [0164, 0454].
- [ ] Name index service: install, search from the app, uninstall [0565].
- [ ] Clipboard history skips items excluded from Windows clipboard history [0567].
- [ ] "Open in Procyon" in Explorer [0540].
- [ ] Local transfer: firewall prompt and a transfer from the Mac [0453].
- [ ] Previous versions from shadow copies and File History [0534].
- [ ] Video playback, comic compression, Notes, Toolbox, vault, favicon [0519, 0562, 0571, 0555, 0569].

## 12. Linux only

- [ ] GNOME and KDE: trash and restore, open, reveal, volumes, thumbnails; follow the checklist in `TASKS/0496-linux-platform-adapter.md` [0496].
- [ ] Saved passwords survive a restart (Secret Service) [0522].
- [ ] Clipboard history on X11 and Wayland: no self-block, password entries skipped [0567].
- [ ] Disk usage on Btrfs or XFS with reflinked files [0516].
- [ ] AppImage or package: drag and drop, video playback, Orca pass [0062, 0519, 0530].

## Suggested order

1. Section 1, then 2 and 7: new code that can lose data or leak secrets.
2. Sections 3 to 6 and 10 on the Mac.
3. Sections 11 and 12 on the other machines.
4. Sections 8 and 9 when a model endpoint is set up.
