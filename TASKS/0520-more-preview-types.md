# 0520 More preview types: fonts, mail, calendar, notebooks, 3D, certificates, executables

Status: open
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

## Agent Notes
- 2026-12-20 claude: drafted from the preview review.
