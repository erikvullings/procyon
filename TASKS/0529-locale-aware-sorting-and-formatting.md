# 0529 Sort names and format numbers and dates in the person's language

Status: open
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
