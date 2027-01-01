# 0570 Calculator with units in the command palette

Status: done
Priority: low
Subsystem: frontend, backend
Depends on: none

## Context
Quick calculations and unit conversions without a separate calculator pane.

## Acceptance Criteria
- Typing `=` in the command palette evaluates the expression as you type, including unit conversions; Enter copies the result.
- Works offline; no currencies.
- Bounded evaluation (time and size) with a clear message for bad input.
- Desktop and browser; i18n.

## Implementation Notes
- Candidate library: `fend-core` (Rust); verify its licence and binary size first.
- Palette: `frontend/src/features/command-palette/`. `=` is taken from 0449, which now uses `,` for settings.
- No sendril tool: `run_code` covers arithmetic. Add one only if sendril is seen getting such questions wrong.

## Agent Notes
- 2027-01-01: Written from a design interview with the user; decisions above are agreed. Not started.
- 2027-01-01: Done. `=` in the palette (`features/command-palette/calculator.ts`) -> `POST /api/v1/calculate` / `calculate` command -> `crates/fm-application/src/calculator.rs`. `fend-core` 1.5.9: MIT, no dependencies, about 0.85 MB in a stripped release binary; no exchange rates or random numbers.
- `fend-core` can abort the process (recursive lambdas overflow the stack) and loops without polling its interrupt (dates, shifts): `:`, backslash, lambda, `=`, `;`, `@`, `<<`, `>>` are refused, at most 2 evaluations run at once and a request waits 2 s. Do not relax this without isolating the evaluation in a subprocess. A runaway one keeps its thread until it ends.
