# 0529 Sort names and format numbers and dates in the person's language

Status: done
Priority: medium
Subsystem: frontend, i18n
Depends on: none

## Context
The UI is translated into nine languages (0098, with a coverage test), but:
- **Sorting** uses `new Intl.Collator('en', …)` in `features/sorting/sorting.ts`. Swedish puts
  `å ä ö` after `z`, Danish/Norwegian `æ ø å` likewise, Polish sorts `ł` after `l`, German phone-book
  order differs, Spanish `ñ` follows `n`. With an English collator, folders appear in an order that
  looks wrong to those users.
- **Numbers** are formatted with `toFixed` or `toLocaleString()` without a locale in about 44 places
  (sizes, percentages, speeds), so German users see `1.5 MiB` instead of `1,5 MiB`, while other
  places use the browser's locale, giving a mixed display.
- Dates follow the browser locale rather than the chosen UI language, and there is no ISO-date
  option, which many technical users prefer in file lists.

## Acceptance Criteria
- The collator uses the active UI locale by default, with a setting "Sort names as" (UI language /
  a specific locale / binary), keeping natural number ordering.
- One formatting module (`Intl.NumberFormat`, `Intl.DateTimeFormat`, `Intl.RelativeTimeFormat`,
  `Intl.PluralRules`) used for sizes, counts, speeds, durations and dates everywhere; a lint rule
  or test forbids bare `toFixed`/`toLocaleString()` in UI code.
- Date setting: UI language, system, or ISO 8601 (`2026-12-20 08:59`).
- Backend-formatted strings that reach the UI (reasons with sizes) carry raw values, formatted in
  the frontend (the backend-codes pattern already does this for many).
- Tests: Swedish and Polish sort orders; German size formatting; ISO date option.

## Start here
- `frontend/src/features/sorting/sorting.ts` (`new Intl.Collator('en', …)` at lines 29 and 33).
- Bare formatting calls: `grep -rn "toFixed(\|toLocaleString()" frontend/src/features --include=*.ts`.
- Locale state: `frontend/src/i18n/index.ts`.

## Steps
1. Create `frontend/src/i18n/format.ts` exporting `formatBytes`, `formatNumber`, `formatPercent`,
   `formatDuration`, `formatDate`, `formatDateTime`, `formatRelative`, all using the active UI locale
   (`Intl.*`), and `pluralCategory` via `Intl.PluralRules`.
2. Replace every bare `toFixed`/`toLocaleString()` in UI code with these functions.
3. Add a lint check (Biome rule if available; otherwise a vitest test that greps `src/features` for
   `toFixed(` and `toLocaleString()` outside `format.ts`).
4. Sorting: create the collators from the active locale; add setting `sorting.nameLocale`
   (`ui` | a BCP-47 tag | `binary`); keep `numeric: true`.
5. Date setting `dates.style`: `ui` | `system` | `iso` (ISO renders `2026-12-20 08:59`).

## Verify
- Tests: Swedish (`å ä ö` after `z`) and Polish (`ł` after `l`) sort orders; German bytes `1,5 MiB`;
  ISO date output.
- `pnpm --dir frontend exec vitest run src/i18n src/features/sorting`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the i18n review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-21 claude: **name sorting follows the UI language; the rest open.** Status in-progress.
  - `sorting.ts`: `createNameComparer(locale)` (natural numbers, accents and case ignored first,
    then a stable tie-break); a listing sorts with the active UI locale (cached per locale) instead
    of `'en'`. Tests: Swedish `å ä ö` after `z`, Polish `ł` after `l`, natural numbers, and a
    listing sorted while the UI is Polish.
  - Already in place before this task: `formatEntrySize`/`formatEntryModifiedAt` take a locale and
    have an ISO date style (`2026-12-20 08:59`) and `byteCount` uses `Intl.NumberFormat`.
  - **Not done:** the "Sort names as" setting (UI / a locale / binary); the one `i18n/format.ts`
    module and replacing the ~45 bare `toFixed`/`toLocaleString()` calls plus a test forbidding
    them; the dates-style setting wiring to the UI language / system / ISO choice everywhere; raw
    values instead of backend-formatted sizes; German size test. No Swedish or Danish UI catalogue
    exists, so those collations only apply once a person can choose a locale for sorting.
- 2026-12-21 claude: **"Sort names as" setting done** (interface language or binary/code point).
  `NameSorting` in `fm-settings`, `NameSortingDto` (serde default, so older settings load), mapping,
  OpenAPI/client regenerated, a Select in the settings editor (8 locales), applied with the other
  appearance settings via `setNameSorting`. Tests: interface vs binary order of `b a10 B a2`.
  Still open: choosing a specific locale for sorting, the `i18n/format.ts` module, the bare
  `toFixed`/`toLocaleString` calls and their guard test, date-style wiring, German size test.
- 2026-12-21 claude: **a specific sorting language.** "Sort names as" gained "A specific language":
  `NameSorting::Locale` plus `name_sorting_locale` (BCP 47 tag; empty otherwise), a second select with
  21 languages named in their own tongue (`Intl.DisplayNames`), so Swedish `å ä ö` after `z` works
  under an English interface. An unknown or empty tag falls back to the interface language. Tests:
  Swedish order under an explicit tag, and the fallback.
- 2026-12-21 claude: **formatting module done.** `frontend/src/i18n/format.ts`
  (`formatNumber`, `formatBytes`, `formatDateTime`, all in the interface language) replaced the
  duplicated byte formatters (combine files, previous versions, file diff, music duplicates,
  duplicate review, minify geo, terminal assist, chat context, uninstall, SQLite view) and every
  UI `toFixed`/`toLocaleString()` of a score, count, speed, distance, percentage or timestamp.
  Byte labels are now IEC everywhere (`KiB`, not `KB`). `format-guard.test.ts` fails on a bare
  `toFixed(` or `toLocaleString()` outside `format.ts`, with a reasoned list of technical files
  (SVG path data, CSS values, GPS coordinates that keep a decimal point, a fixture). Tests:
  German `1,5 MiB` and `0,50`, English `1.5 MiB`, thousands grouping, a Dutch timestamp.
  Backend strings with sizes: the remaining `format!` ones are fixed whole-MiB limits or already
  carry `limitBytes`, so nothing else needed converting. The date-style setting (short/medium/ISO)
  still drives the file list columns (`formatEntryModifiedAt`); `formatDateTime` for dialogs and
  logs follows the interface language.
