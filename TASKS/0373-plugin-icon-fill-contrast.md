# 0373 Plugin icon fills keep contrast on every surface

Status: done
Priority: medium
Subsystem: frontend
Depends on: 0092, 0372

## Context
Under the Gruvbox theme the active row's Catppuccin icons were nearly invisible. The icon set
fills most glyphs with `#cdd6f4`, Catppuccin's near-white text colour, and plugin SVGs keep their
own fills, so they ignore the row text colour. On the yellow cursor fill the white parts vanished.
A fix that recoloured that one hex would have been Gruvbox-specific and wrong on light themes.

## Acceptance Criteria
- Each hex `fill` in a plugin icon is at least 3:1 against the surface the icon sits on, in every
  theme; otherwise it becomes the row text colour.
- Surfaces are `pane`, `selected` and `cursor`, matching the row CSS.
- Cost stays O(1) per render: the variant is cached per surface and rebuilt only on theme change.
- Tests cover substitution, and every theme's text and Catppuccin fills against each surface.

## Implementation Notes
- `frontend/src/themes/contrast.ts`: hex parsing, WCAG ratio, sRGB mix.
- `frontend/src/themes/icon-fill.ts`: `iconFillPaletteFor(colours)`, the active palette,
  `substituteIconFills`.
- `frontend/src/themes/plugin-icon-theme.ts`: per-surface variant cache in `rendererFromSvgMarkup`.
- `frontend/src/components/icons.ts`: `IconBackground` and `IconAttrs.background`.
- `frontend/src/features/directory-table/directory-table.ts`: row surface from cursor, blur,
  rename and selection state.
- `frontend/src/themes/apply-theme.ts` sets the palette; `app/settings-wiring.ts` redraws on system
  theme change.

## Agent Notes
- Approximations: the `selected` surface mixes selection 42% over the surface, as the CSS does. An
  inactive pane's cursor row has no fill, but still resolves against `cursor`. Both are only cosmetic.
- Not yet checked in Tauri or a browser pane; covered by unit tests only.
