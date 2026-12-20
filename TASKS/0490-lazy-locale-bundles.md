# 0490 Load only the active locale

Status: open
Priority: low
Subsystem: frontend, i18n
Depends on: none

## Context
`frontend/src/i18n/index.ts` imports all eight locale modules eagerly; each is ~5 100–5 300 lines.
Every start parses seven unused dictionaries, which counts against the startup work 0461 and 0440
care about, and every new string touches eight large files in one change.

## Acceptance Criteria
- English stays bundled as the fallback; other locales load with dynamic `import()` when selected
  (and before first paint when the saved locale is not English, without a flash of English).
- Tauri and HTTP builds both work offline (locales are bundled assets, not fetched remotely).
- A check (vitest or script) that every locale has the same keys and placeholders as English, so
  splitting does not hide missing strings.
- Measure bundle size and time to first paint before/after; record in the PR.

## Agent Notes
- 2026-12-19 claude: drafted from the general architecture review.
