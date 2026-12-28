# 0520 More preview types: fonts, mail, calendar, notebooks, 3D, certificates, executables

Status: in progress
Priority: low
Subsystem: frontend, backend, viewers
Depends on: none

## Context
The viewer covers text, code, Markdown, HTML, images, audio, video, PDF, EPUB, comics, DOCX, PPTX,
spreadsheets/CSV, SQLite, playlists, maps (GeoJSON/GPX/KML) and hex. Common files that still fall
back to hex or "no preview":
- fonts (`.ttf`, `.otf`, `.woff2`): a specimen;
- mail (`.eml`, Outlook `.msg`): headers, body, attachments;
- calendar and contacts (`.ics`, `.vcf`);
- Jupyter notebooks (`.ipynb`): cells and stored outputs;
- 3D models (`.glb`/`.gltf`, `.stl`, `.obj`);
- certificates and keys (`.pem`, `.crt`, `.cer`, `.p12`): subject, issuer, validity, fingerprints;
- executables and bundles (PE, ELF, Mach-O, `.app`, `.apk`): architecture, signature, version.

## Acceptance Criteria
- One preview per type above, read-only. HTML parts (mail bodies, notebook outputs) are sanitised
  with DOMPurify, and remote content is blocked by default, as in the HTML preview.
- `.msg` and `.eml` attachments can be opened or saved through the archive-like virtual location
  pattern.
- Certificates never display private key material; a `.p12` asks for its password and shows only the
  public parts.
- 3D preview uses a light renderer loaded on demand; large models are capped.
- Each type has a fixture and a preview test; the mock runtime renders them too.

## Start here
- Viewer dispatch: `frontend/src/features/preview/file-viewer-controller.ts`; existing sanitised
  HTML preview (search `DOMPurify` in `frontend/src/features/preview/`).
- Archive-like virtual locations for attachments: `crates/fm-archive/src/lib.rs` pattern.

## Steps
One PR per type, in this order: fonts, certificates, `.ics`/`.vcf`, notebooks, mail, executables, 3D.
1. Fonts: load with `FontFace` from a blob URL; specimen with sizes 12–72, glyph grid, name table
   (family, style, version) parsed by `ttf-parser` on the backend.
2. Certificates: backend parses PEM/DER (`x509-parser`); shows subject, issuer, validity, SANs, key
   type/size, SHA-256 fingerprint. `.p12` asks for a password and shows only certificates. Never
   display private key bytes.
3. `.ics`/`.vcf`: parse with a small line-unfolding parser; list events (start, end, title, location)
   and contacts (name, phones, emails).
4. Notebooks: render cells (Markdown via the existing renderer, code with syntax colours, outputs:
   text, PNG, sanitised HTML).
5. Mail: `.eml` via `mail-parser`; `.msg` via a CFB reader (`cfb` crate); headers, body (sanitised,
   remote content blocked), attachments listed and openable through a virtual location.
6. Executables: `goblin` for PE/ELF/Mach-O (architecture, entry, sections, version resource,
   code-signature presence); `.app` reads `Info.plist`; `.apk` reads `AndroidManifest.xml` (binary XML).
7. 3D: lazy-load a small renderer (`three` with GLTFLoader/STLLoader/OBJLoader) only when opening such
   a file; cap at 50 MB.

## Verify
- A fixture and preview test per type; mock runtime renders each.
- `pnpm --dir frontend exec vitest run src/features/preview`; `cargo nextest run -p fm-application
  preview`; `pnpm api:check`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the preview review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-28 claude: steps 1–4 done (fonts, certificates, `.ics`/`.vcf`, notebooks), one commit
  each. Open: mail, executables, 3D (steps 5–7). Renderers live in
  `frontend/src/features/preview/document/` (add a kind in `document-kind.ts`, a loader case and a
  view); font and certificate parsing in `fm-metadata`. Choices: `.ics`/`.vcf`/notebooks are parsed
  in the frontend; fonts load from an `ArrayBuffer` (no blob URL); `.pem/.crt/.cer/.der` no longer
  open as raw text, except a file with neither certificate nor private key ("Show as text"); a
  content search opens calendars and notebooks as text. PKCS#12 is read by `p12-keystore`, which
  decrypts key bags in memory before they are dropped. Not checked by hand in the Tauri app.
