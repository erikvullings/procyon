# 0490 Load only the active locale

Status: done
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

## Start here
- `frontend/src/i18n/index.ts` (eager imports of all locales), locale files in `frontend/src/i18n/`.
- Existing coverage test: `frontend/src/i18n/translation-coverage.test.ts`.

## Steps
1. Keep `en` statically imported. Replace the other imports with a `const loaders: Record<Locale, ()
   => Promise<Dictionary>> = { de: () => import('./de'), … }`.
2. `setLocale(locale)` awaits the loader before switching; app startup awaits the saved locale before
   first render (no English flash).
3. Extend `translation-coverage.test.ts` so every locale has the same keys and placeholders as `en`.
4. Run `pnpm build` before and after; record bundle sizes in the PR description.

## Verify
- `pnpm --dir frontend exec vitest run src/i18n`
- `pnpm build` (check the main chunk shrank); `pnpm run lint`

## Agent Notes
- 2026-12-19 claude: drafted from the general architecture review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-29 claude: implemented.
  - `frontend/src/i18n/catalogue-loader.ts`: English stays bundled; the other seven locales load
    with `import()` (`loadLocale`, de-duplicated; `loadedCatalogue` throws until loaded).
    `index.ts` keeps `setLocale` synchronous: a loaded locale applies at once, an unloaded one
    applies when it arrives unless another was requested meanwhile.
  - Startup: `loadStartupLocale()` (in `main.ts`, before mount) loads the locale remembered in
    `localStorage` (`procyon.locale`, written on every applied locale), so the first frame is not
    English. Settings still decide the real locale once read; a mismatch flashes once.
  - Tests: `load-all-locales.setup.ts` (vitest setup) preloads every locale for the existing
    synchronous tests; `lazy-locales.test.ts` covers the lazy path; `translation-coverage.test.ts`
    gained a placeholder parity check per locale.
  - Bundle (`vite build`, raw / gzip): main `index` chunk 6,485.69 kB / 1,952.19 kB before,
    4,422.74 kB / 1,273.17 kB after (-2,063 kB / -679 kB gzip). Each locale is a 287–308 kB chunk.
  - Not measured: time to first paint in the app; the Tauri and offline behaviour of the lazy
    chunks (they are bundled assets, not run here). Hot reload of non-English catalogues reloads
    the page.
  - Verified: `tsc --noEmit`, `biome check .`, full frontend suite (512 files, 5552 tests).
  - Review: fixed a regression found by the suite (the setup file had registered the error
    localiser for every test, moved the loader into its own module so it has no side effects).
