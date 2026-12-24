import m from 'mithril';
import type { IconAttrs } from './icons';

/**
 * Vendored subset of Tabler Icons (task 0094), used for the workspace
 * toolbar's navigation/utility buttons.
 *
 * Vendored from https://github.com/tabler/tabler-icons (MIT licensed,
 * Copyright (c) 2020-2024 Paweł Kuna) — a curated subset of the
 * `icons/outline/*.svg` sources, reproduced verbatim below rather than
 * imported as an asset, since only a handful of glyphs are needed and the
 * codebase already follows this vendoring convention (see `./icons.ts`).
 */

/** Builds an icon renderer from one vendored icon's inner SVG markup (`<path>` elements). */
function trustedStrokeIcon(innerMarkup: string, extraClass: string, filled = false) {
  return (attrs?: IconAttrs): m.Children => {
    const size = attrs?.size ?? 18;
    return m(
      `svg.fm-icon.fm-icon-tabler.${extraClass}${
        attrs?.className === undefined ? '' : `.${attrs.className}`
      }`,
      {
        'aria-hidden': 'true',
        viewBox: '0 0 24 24',
        width: size,
        height: size,
        fill: filled ? 'currentColor' : 'none',
        stroke: 'currentColor',
        'stroke-width': '2',
        'stroke-linecap': 'round',
        'stroke-linejoin': 'round',
      },
      // Safe: `innerMarkup` is a hardcoded constant vendored at build time, never user input.
      m.trust(innerMarkup),
    );
  };
}

/** "arrow-left" — back navigation. */
export const arrowLeftIcon = trustedStrokeIcon(
  '<path d="M5 12l14 0" /><path d="M5 12l6 6" /><path d="M5 12l6 -6" />',
  'fm-icon-arrow-left',
);

/** "arrow-right" — forward navigation. */
export const arrowRightIcon = trustedStrokeIcon(
  '<path d="M5 12l14 0" /><path d="M13 18l6 -6" /><path d="M13 6l6 6" />',
  'fm-icon-arrow-right',
);

/** "corner-left-up" — navigate to parent directory. */
export const cornerLeftUpIcon = trustedStrokeIcon(
  '<path d="M18 18h-6a3 3 0 0 1 -3 -3v-10l-4 4m8 0l-4 -4" />',
  'fm-icon-corner-left-up',
);

/** "search" — find files. */
export const searchIcon = trustedStrokeIcon(
  '<path d="M3 10a7 7 0 1 0 14 0a7 7 0 1 0 -14 0" /><path d="M21 21l-6 -6" />',
  'fm-icon-search',
);

/** "message-circle" — semantic library assistant. */
export const messageCircleIcon = trustedStrokeIcon(
  '<path d="M3 20l1.3 -3.9a9 8 0 1 1 3.4 2.9l-4.7 1" />',
  'fm-icon-message-circle',
);

/** "star" — an unpinned saved search. */
export const starIcon = trustedStrokeIcon(
  '<path d="M12 17.75l-6.172 3.245l1.179 -6.873l-4.993 -4.867l6.902 -1.003l3.086 -6.252l3.086 6.252l6.902 1.003l-4.993 4.867l1.179 6.873z" />',
  'fm-icon-star',
);

/** "star-filled" — a saved search pinned as a smart folder. */
export const starFilledIcon = trustedStrokeIcon(
  '<path fill="currentColor" stroke="none" d="M12 17.75l-6.172 3.245l1.179 -6.873l-4.993 -4.867l6.902 -1.003l3.086 -6.252l3.086 6.252l6.902 1.003l-4.993 4.867l1.179 6.873z" />',
  'fm-icon-star-filled',
);

/** "folder-open" — open a saved search in the current pane. */
export const folderOpenIcon = trustedStrokeIcon(
  '<path d="M5 19l14 0a2 2 0 0 0 2 -2l0 -8a2 2 0 0 0 -2 -2l-7 0l-2 -2l-5 0a2 2 0 0 0 -2 2l0 10a2 2 0 0 0 2 2z" /><path d="M3 11l18 0" />',
  'fm-icon-folder-open',
);

/** Shopping basket for the workspace collection tool. */
export const basketIcon = trustedStrokeIcon(
  '<path d="M3 10h18l-2 11H5L3 10z" /><path d="M7 10l5 -7l5 7" /><path d="M9 14v4m6 -4v4" />',
  'fm-icon-basket',
);

/** Basket with its lid lifted — shown while the collection basket tab is open. */
export const basketOpenIcon = trustedStrokeIcon(
  '<path d="M3 12h18l-2 9H5l-2 -9z" /><path d="M9 15v3m6 -3v3" /><path d="M3 10l15.5 -6.5" /><path d="M9.6 7.5l-.8 -1.8l2.8 -1.2l.8 1.8" />',
  'fm-icon-basket-open',
);

/** Directory hierarchy — include nested directories in a search. */
export const directoryTreeIcon = (attrs?: IconAttrs): m.Children => {
  const size = attrs?.size ?? 18;
  return m(
    `svg.fm-icon.fm-icon-tabler.fm-icon-directory-tree${
      attrs?.className === undefined ? '' : `.${attrs.className}`
    }`,
    {
      'aria-hidden': 'true',
      viewBox: '1.5 0.5 12 15',
      width: size,
      height: size,
      fill: 'none',
      stroke: 'currentColor',
      'stroke-linecap': 'square',
    },
    m('path', {
      d: 'M2 1v11h4m-4 -7h4m0 -2h2l2 2h3v3h-7Zm0 7h2l2 2h3v3h-7Z',
    }),
  );
};

/** "columns" — open a saved search in the opposite pane. */
export const columnsIcon = trustedStrokeIcon(
  '<path d="M4 4m0 2a2 2 0 0 1 2 -2h12a2 2 0 0 1 2 2v12a2 2 0 0 1 -2 2h-12a2 2 0 0 1 -2 -2z" /><path d="M12 4l0 16" />',
  'fm-icon-columns',
);

/** "browser-plus" — open a saved search in a new tab. */
export const browserPlusIcon = trustedStrokeIcon(
  '<path d="M4 8h16" /><path d="M8 4v4" /><path d="M6 4h12a2 2 0 0 1 2 2v12a2 2 0 0 1 -2 2h-12a2 2 0 0 1 -2 -2v-12a2 2 0 0 1 2 -2z" /><path d="M12 12v5" /><path d="M9.5 14.5h5" />',
  'fm-icon-browser-plus',
);

/** "file-search" — find text within files. */
export const contentSearchIcon = trustedStrokeIcon(
  '<path d="M14 3v4a1 1 0 0 0 1 1h4" /><path d="M12 21h-5a2 2 0 0 1 -2 -2v-14a2 2 0 0 1 2 -2h7l5 5v4.5" /><path d="M16.5 17a2.5 2.5 0 1 0 5 0a2.5 2.5 0 0 0 -5 0" /><path d="M21 21l-1.5 -1.5" />',
  'fm-icon-content-search',
);

/** "chart-scatter" — corpus theme map. */
export const themeMapIcon = trustedStrokeIcon(
  '<path d="M3 3v18h18" /><path d="M8 15v.01" /><path d="M11 9v.01" /><path d="M16 7v.01" /><path d="M17 15v.01" /><path d="M13 13v.01" />',
  'fm-icon-theme-map',
);

/** "command" — command palette. */
export const commandIcon = trustedStrokeIcon(
  '<path d="M7 9a2 2 0 1 1 2 -2v10a2 2 0 1 1 -2 -2h10a2 2 0 1 1 -2 2v-10a2 2 0 1 1 2 2h-10" />',
  'fm-icon-command',
);

/** "switch-horizontal"-style compare glyph — compare the two panes' directories (task 0075). */
export const compareIcon = trustedStrokeIcon(
  '<path d="M3 8l4 -4l4 4" /><path d="M7 4l0 9" /><path d="M21 16l-4 4l-4 -4" /><path d="M17 20l0 -9" />',
  'fm-icon-compare',
);

/** "list" — plain table view (task 0134). */
export const listIcon = trustedStrokeIcon(
  '<path d="M9 6l11 0" /><path d="M9 12l11 0" /><path d="M9 18l11 0" /><path d="M5 6l0 .01" /><path d="M5 12l0 .01" /><path d="M5 18l0 .01" />',
  'fm-icon-list',
);

/** "adjustments-horizontal" — grouped tools and utilities. */
export const adjustmentsHorizontalIcon = trustedStrokeIcon(
  '<path d="M4 6l5 0" /><path d="M15 6l5 0" /><path d="M9 4l0 4" />' +
    '<path d="M4 12l9 0" /><path d="M17 12l3 0" /><path d="M13 10l0 4" />' +
    '<path d="M4 18l3 0" /><path d="M11 18l9 0" /><path d="M7 16l0 4" />',
  'fm-icon-adjustments-horizontal',
);

/** "menu-2" — compact document-navigation menu. */
export const menuIcon = trustedStrokeIcon(
  '<path d="M4 6l16 0" /><path d="M4 12l16 0" /><path d="M4 18l16 0" />',
  'fm-icon-menu',
);

/** "settings" — gear, for the settings button. */
export const settingsIcon = trustedStrokeIcon(
  '<path d="M10.325 4.317c.426 -1.756 2.924 -1.756 3.35 0a1.724 1.724 0 0 0 2.573 1.066c1.543 -.94 3.31 .826 2.37 2.37a1.724 1.724 0 0 0 1.065 2.572c1.756 .426 1.756 2.924 0 3.35a1.724 1.724 0 0 0 -1.066 2.573c.94 1.543 -.826 3.31 -2.37 2.37a1.724 1.724 0 0 0 -2.572 1.065c-.426 1.756 -2.924 1.756 -3.35 0a1.724 1.724 0 0 0 -2.573 -1.066c-1.543 .94 -3.31 -.826 -2.37 -2.37a1.724 1.724 0 0 0 -1.065 -2.572c-1.756 -.426 -1.756 -2.924 0 -3.35a1.724 1.724 0 0 0 1.066 -2.573c-.94 -1.543 .826 -3.31 2.37 -2.37c1 .608 2.296 .07 2.572 -1.065" /><path d="M9 12a3 3 0 1 0 6 0a3 3 0 0 0 -6 0" />',
  'fm-icon-settings',
);

/** "help-circle" — question mark in a circle, for the help button. */
export const helpIcon = trustedStrokeIcon(
  '<path d="M3 12a9 9 0 1 0 18 0a9 9 0 1 0 -18 0" /><path d="M12 17l0 .01" /><path d="M12 13.5a1.5 1.5 0 0 1 1 -1.5a2.6 2.6 0 1 0 -3 -4" />',
  'fm-icon-help',
);

/** "star" — a favourite location or the favourites command: outline when not starred. */
export const favouriteStarIcon = trustedStrokeIcon(
  '<path d="M12 17.75l-6.172 3.245l1.179 -6.873l-5 -4.867l6.9 -1l3.086 -6.253l3.086 6.253l6.9 1l-5 4.867l1.179 6.873l-6.158 -3.245" />',
  'fm-icon-favourite-star',
);

/** "star" filled — the current location is already a favourite, like a starred bookmark. */
export const favouriteStarFilledIcon = trustedStrokeIcon(
  '<path d="M12 17.75l-6.172 3.245l1.179 -6.873l-5 -4.867l6.9 -1l3.086 -6.253l3.086 6.253l6.9 1l-5 4.867l1.179 6.873l-6.158 -3.245" />',
  'fm-icon-favourite-star-filled',
  true,
);

/** "corner-down-left" — submit with the Enter key. */
export const cornerDownLeftIcon = trustedStrokeIcon(
  '<path d="M18 6v6a3 3 0 0 1 -3 3h-10l4 -4m0 8l-4 -4" />',
  'fm-icon-corner-down-left',
);

/** "plus" — add the current location to favourites. */
export const plusIcon = trustedStrokeIcon(
  '<path d="M12 5l0 14" /><path d="M5 12l14 0" />',
  'fm-icon-plus',
);

/** "plug" — connection management. */
export const plugIcon = trustedStrokeIcon(
  '<path d="M7 8h10v4a5 5 0 0 1 -10 0v-4z" />' +
    '<path d="M9 8v-5" /><path d="M15 8v-5" /><path d="M12 17v4" />',
  'fm-icon-plug',
);

/** "layout-grid" — workspace switcher. */
export const layoutGridIcon = trustedStrokeIcon(
  '<path d="M4 5a1 1 0 0 1 1 -1h4a1 1 0 0 1 1 1v4a1 1 0 0 1 -1 1h-4a1 1 0 0 1 -1 -1l0 -4" />' +
    '<path d="M14 5a1 1 0 0 1 1 -1h4a1 1 0 0 1 1 1v4a1 1 0 0 1 -1 1h-4a1 1 0 0 1 -1 -1l0 -4" />' +
    '<path d="M4 15a1 1 0 0 1 1 -1h4a1 1 0 0 1 1 1v4a1 1 0 0 1 -1 1h-4a1 1 0 0 1 -1 -1l0 -4" />' +
    '<path d="M14 15a1 1 0 0 1 1 -1h4a1 1 0 0 1 1 1v4a1 1 0 0 1 -1 1h-4a1 1 0 0 1 -1 -1l0 -4" />',
  'fm-icon-layout-grid',
);

/** "arrows-sort" — the grid view's sort menu toggle (task 0134). */
export const arrowsSortIcon = trustedStrokeIcon(
  '<path d="M3 9l4 -4l4 4" /><path d="M7 5l0 14" /><path d="M13 15l4 4l4 -4" /><path d="M17 19l0 -14" />',
  'fm-icon-arrows-sort',
);
/** "photo" — the grid view's photo-mode (day grouping) toggle (task 0134). */
export const photoIcon = trustedStrokeIcon(
  '<path d="M15 8h.01" />' +
    '<path d="M3 6a3 3 0 0 1 3 -3h12a3 3 0 0 1 3 3v12a3 3 0 0 1 -3 3h-12a3 3 0 0 1 -3 -3v-12z" />' +
    '<path d="M3 16l5 -5c.928 -.893 2.072 -.893 3 0l5 5" />' +
    '<path d="M14 14l1 -1c.928 -.893 2.072 -.893 3 0l3 3" />',
  'fm-icon-photo',
);

/** "grid-dots" — the pane's View toggle when in grid mode; kept visually distinct from
 * `layoutGridIcon` (used by the unrelated workspace switcher button) so the two aren't confused. */
export const gridDotsIcon = trustedStrokeIcon(
  '<path d="M5 8m-1 0a1 1 0 1 0 2 0a1 1 0 1 0 -2 0" />' +
    '<path d="M12 8m-1 0a1 1 0 1 0 2 0a1 1 0 1 0 -2 0" />' +
    '<path d="M19 8m-1 0a1 1 0 1 0 2 0a1 1 0 1 0 -2 0" />' +
    '<path d="M5 12m-1 0a1 1 0 1 0 2 0a1 1 0 1 0 -2 0" />' +
    '<path d="M12 12m-1 0a1 1 0 1 0 2 0a1 1 0 1 0 -2 0" />' +
    '<path d="M19 12m-1 0a1 1 0 1 0 2 0a1 1 0 1 0 -2 0" />' +
    '<path d="M5 16m-1 0a1 1 0 1 0 2 0a1 1 0 1 0 -2 0" />' +
    '<path d="M12 16m-1 0a1 1 0 1 0 2 0a1 1 0 1 0 -2 0" />' +
    '<path d="M19 16m-1 0a1 1 0 1 0 2 0a1 1 0 1 0 -2 0" />',
  'fm-icon-grid-dots',
);

/** "dots" — compact overflow actions. */
export const dotsIcon = trustedStrokeIcon(
  '<path d="M5 12m-1 0a1 1 0 1 0 2 0a1 1 0 1 0 -2 0" /><path d="M12 12m-1 0a1 1 0 1 0 2 0a1 1 0 1 0 -2 0" /><path d="M19 12m-1 0a1 1 0 1 0 2 0a1 1 0 1 0 -2 0" />',
  'fm-icon-dots',
);

/** "x" — close a dialog/disclosure panel. */
export const closeIcon = trustedStrokeIcon(
  '<path d="M18 6l-12 12" /><path d="M6 6l12 12" />',
  'fm-icon-close',
);

/** "chevron-right" — collapsed expand/collapse state (directory-tree sidebar, task 0139). */
export const chevronRightIcon = trustedStrokeIcon(
  '<path d="M9 6l6 6l-6 6" />',
  'fm-icon-chevron-right',
);

/** "chevron-down" — expanded expand/collapse state (directory-tree sidebar, task 0139). */
export const chevronDownIcon = trustedStrokeIcon(
  '<path d="M6 9l6 6l6 -6" />',
  'fm-icon-chevron-down',
);

/** "chevron-up" — expanded answer disclosure. */
export const chevronUpIcon = trustedStrokeIcon('<path d="M6 15l6 -6l6 6" />', 'fm-icon-chevron-up');

/** "eye-off" — hidden-entry indicator in the directory table's name column. */
export const eyeOffIcon = trustedStrokeIcon(
  '<path d="M10.585 10.587a2 2 0 0 0 2.829 2.828" />' +
    '<path d="M16.681 16.673a8.717 8.717 0 0 1 -4.681 1.327c-3.6 0 -6.6 -2 -9 -6c1.272 -2.12 2.712 -3.678 4.32 -4.674m2.86 -1.146a9.055 9.055 0 0 1 1.82 -.18c3.6 0 6.6 2 9 6c-.666 1.11 -1.379 2.067 -2.138 2.87" />' +
    '<path d="M3 3l18 18" />',
  'fm-icon-eye-off',
);

/** "brain" — knowledge search: allow general model knowledge in answers. */
export const brainIcon = trustedStrokeIcon(
  '<path d="M15.5 13a3.5 3.5 0 0 0 -3.5 3.5v1a3.5 3.5 0 0 0 7 0v-1.8" />' +
    '<path d="M8.5 13a3.5 3.5 0 0 1 3.5 3.5v1a3.5 3.5 0 0 1 -7 0v-1.8" />' +
    '<path d="M17.5 16a3.5 3.5 0 0 0 0 -7h-.5" />' +
    '<path d="M19 9.3v-2.8a3.5 3.5 0 0 0 -7 0" />' +
    '<path d="M6.5 16a3.5 3.5 0 0 1 0 -7h.5" />' +
    '<path d="M5 9.3v-2.8a3.5 3.5 0 0 1 7 0v10" />',
  'fm-icon-brain',
);

/** "tool" wrench — terminal block: suggest a fix for a failed command. */
export const wrenchIcon = trustedStrokeIcon(
  '<path d="M7 10h3v-3l-3.5 -3.5a6 6 0 0 1 8 8l6 6a2 2 0 0 1 -3 3l-6 -6a6 6 0 0 1 -8 -8l3.5 3.5" />',
  'fm-icon-wrench',
);

/** "sparkles" — knowledge search: the ask bar for generated answers. */
export const sparklesIcon = trustedStrokeIcon(
  '<path d="M16 18a2 2 0 0 1 2 2a2 2 0 0 1 2 -2a2 2 0 0 1 -2 -2a2 2 0 0 1 -2 2zm0 -12a2 2 0 0 1 2 2a2 2 0 0 1 2 -2a2 2 0 0 1 -2 -2a2 2 0 0 1 -2 2zm-7 12a6 6 0 0 1 6 -6a6 6 0 0 1 -6 -6a6 6 0 0 1 -6 6a6 6 0 0 1 6 6z" />',
  'fm-icon-sparkles',
);

/** "cloud" — knowledge search: the answer profile is a cloud endpoint. */
export const cloudIcon = trustedStrokeIcon(
  '<path d="M6.657 18c-2.572 0 -4.657 -2.007 -4.657 -4.483c0 -2.475 2.085 -4.482 4.657 -4.482c.393 -1.762 1.794 -3.2 3.675 -3.773c1.88 -.572 3.956 -.193 5.444 1c1.488 1.19 2.162 3.007 1.77 4.769h.99c1.913 0 3.464 1.56 3.464 3.486c0 1.927 -1.551 3.487 -3.465 3.487h-11.878" />',
  'fm-icon-cloud',
);

/** "filter" — the pane's inline quick-filter box. */
export const filterIcon = trustedStrokeIcon(
  '<path d="M4 4h16v2.172a2 2 0 0 1 -.586 1.414l-4.414 4.414v7l-6 2v-8.5l-4.414 -4.414a2 2 0 0 1 -.586 -1.414v-2.172z" />',
  'fm-icon-filter',
);

/** "link" — symbolic-link indicator in the directory table's name column. */
export const linkIcon = trustedStrokeIcon(
  '<path d="M9 15l6 -6" />' +
    '<path d="M11 6l.463 -.536a5 5 0 0 1 7.071 7.072l-.534 .464" />' +
    '<path d="M13 18l-.397 .534a5.068 5.068 0 0 1 -7.127 0a4.972 4.972 0 0 1 0 -7.071l.523 -.461" />',
  'fm-icon-link',
);

/** "progress" — the operation centre (running and finished file operations); deliberately unlike
 * the pane's list/grid view icons. */
export const operationsIcon = trustedStrokeIcon(
  '<path d="M10 20.777a8.942 8.942 0 0 1 -2.48 -.969" />' +
    '<path d="M14 3.223a9.003 9.003 0 0 1 0 17.554" />' +
    '<path d="M4.579 17.093a8.961 8.961 0 0 1 -1.227 -2.592" />' +
    '<path d="M3.124 10.5c.16 -.95 .468 -1.85 .9 -2.675l.169 -.305" />' +
    '<path d="M6.907 4.579a8.954 8.954 0 0 1 3.093 -1.356" />',
  'fm-icon-operations',
);

/** "link-off" — synchronized browsing switched off (the struck-through counterpart of `linkIcon`). */
export const linkOffIcon = trustedStrokeIcon(
  '<path d="M9 15l3 -3m2 -2l1 -1" />' +
    '<path d="M11 6l.463 -.536a5 5 0 0 1 7.071 7.072l-.534 .464" />' +
    '<path d="M3 3l18 18" />' +
    '<path d="M13 18l-.397 .534a5.068 5.068 0 0 1 -7.127 0a4.972 4.972 0 0 1 0 -7.071l.524 -.463" />',
  'fm-icon-link-off',
);

/** "activity" — diagnostics / system health indicator. */
export const activityIcon = trustedStrokeIcon(
  '<path d="M3 12h4l3 8l4 -16l3 8h4" />',
  'fm-icon-activity',
);

/** "git-fork" — start a new conversation from an earlier message (task 0359). */
export const gitForkIcon = trustedStrokeIcon(
  '<path d="M12 18m-2 0a2 2 0 1 0 4 0a2 2 0 1 0 -4 0" />' +
    '<path d="M7 6m-2 0a2 2 0 1 0 4 0a2 2 0 1 0 -4 0" />' +
    '<path d="M17 6m-2 0a2 2 0 1 0 4 0a2 2 0 1 0 -4 0" />' +
    '<path d="M7 8v2a2 2 0 0 0 2 2h6a2 2 0 0 0 2 -2v-2" />' +
    '<path d="M12 12l0 4" />',
  'fm-icon-git-fork',
);

/** "git-branch" — the working tree's current branch in the status bar (task 0331). */
export const gitBranchIcon = trustedStrokeIcon(
  '<path d="M7 18m-2 0a2 2 0 1 0 4 0a2 2 0 1 0 -4 0" />' +
    '<path d="M7 6m-2 0a2 2 0 1 0 4 0a2 2 0 1 0 -4 0" />' +
    '<path d="M17 6m-2 0a2 2 0 1 0 4 0a2 2 0 1 0 -4 0" />' +
    '<path d="M7 8l0 8" />' +
    '<path d="M9 18h6a2 2 0 0 0 2 -2v-5" />' +
    '<path d="M14 14l3 -3l3 3" />',
  'fm-icon-git-branch',
);

/** "copy" — copy text/image content or a metadata field to the clipboard. */
export const copyIcon = trustedStrokeIcon(
  '<path d="M9 3m0 2a2 2 0 0 1 2 -2h2a2 2 0 0 1 2 2v0a2 2 0 0 1 -2 2h-2a2 2 0 0 1 -2 -2z" />' +
    '<path d="M9 5h-2a2 2 0 0 0 -2 2v12a2 2 0 0 0 2 2h10a2 2 0 0 0 2 -2v-12a2 2 0 0 0 -2 -2h-2" />',
  'fm-icon-copy',
);

/** "check" — transient successful copy feedback. */
export const checkIcon = trustedStrokeIcon('<path d="M5 12l4 4l10 -10" />', 'fm-icon-check');

/** "pencil" — rename a workspace. */
export const pencilIcon = trustedStrokeIcon(
  '<path d="M4 20h4l10.5 -10.5a2.828 2.828 0 1 0 -4 -4l-10.5 10.5v4" />' +
    '<path d="M13.5 6.5l4 4" />',
  'fm-icon-pencil',
);

/** "trash" — delete a workspace. */
export const trashIcon = trustedStrokeIcon(
  '<path d="M4 7l16 0" />' +
    '<path d="M10 11l0 6" />' +
    '<path d="M14 11l0 6" />' +
    '<path d="M5 7l1 12a2 2 0 0 0 2 2h8a2 2 0 0 0 2 -2l1 -12" />' +
    '<path d="M9 7v-3a1 1 0 0 1 1 -1h4a1 1 0 0 1 1 1v3" />',
  'fm-icon-trash',
);

/** "external-link" — open a workspace in its own OS window (task 0143). */
export const externalLinkIcon = trustedStrokeIcon(
  '<path d="M12 6h-6a2 2 0 0 0 -2 2v10a2 2 0 0 0 2 2h10a2 2 0 0 0 2 -2v-6" />' +
    '<path d="M11 13l9 -9" />' +
    '<path d="M15 4h5v5" />',
  'fm-icon-external-link',
);

/** "info-circle" — the F3 viewer's metadata/properties sub-panel toggle. */
export const infoCircleIcon = trustedStrokeIcon(
  '<path d="M3 12a9 9 0 1 0 18 0a9 9 0 0 0 -18 0" /><path d="M12 9h.01" /><path d="M11 12h1v4h1" />',
  'fm-icon-info-circle',
);

/** "refresh" — the workspace switcher's per-row "Update" (resync) button. */
export const refreshIcon = trustedStrokeIcon(
  '<path d="M20 11a8.1 8.1 0 0 0 -15.5 -2m-.5 -4v4h4" />' +
    '<path d="M4 13a8.1 8.1 0 0 0 15.5 2m.5 4v-4h-4" />',
  'fm-icon-refresh',
);

/** "layout-sidebar" — show or hide a view's side list. */
export const layoutSidebarIcon = trustedStrokeIcon(
  '<path d="M4 4m0 2a2 2 0 0 1 2 -2h12a2 2 0 0 1 2 2v12a2 2 0 0 1 -2 2h-12a2 2 0 0 1 -2 -2z" /><path d="M9 4l0 16" />',
  'fm-icon-layout-sidebar',
);

/** "arrow-bar-to-right" — open a folder in the other pane. */
export const arrowBarToRightIcon = trustedStrokeIcon(
  '<path d="M14 12l-10 0" /><path d="M14 12l-4 4" /><path d="M14 12l-4 -4" /><path d="M20 4l0 16" />',
  'fm-icon-arrow-bar-to-right',
);

/** "player-play" — start playback. */
/** "player-stop" — stop an operation in progress. */
export const playerStopIcon = trustedStrokeIcon(
  '<path d="M5 5m0 1a1 1 0 0 1 1 -1h12a1 1 0 0 1 1 1v12a1 1 0 0 1 -1 1h-12a1 1 0 0 1 -1 -1z" />',
  'fm-icon-player-stop',
);

export const playerPlayIcon = trustedStrokeIcon(
  '<path d="M7 4v16l13 -8z" />',
  'fm-icon-player-play',
);

/** "player-pause" — pause playback. */
export const playerPauseIcon = trustedStrokeIcon(
  '<path d="M6 5m0 1a1 1 0 0 1 1 -1h2a1 1 0 0 1 1 1v12a1 1 0 0 1 -1 1h-2a1 1 0 0 1 -1 -1z" /><path d="M14 5m0 1a1 1 0 0 1 1 -1h2a1 1 0 0 1 1 1v12a1 1 0 0 1 -1 1h-2a1 1 0 0 1 -1 -1z" />',
  'fm-icon-player-pause',
);

/** "player-skip-forward" — next track. */
export const playerSkipForwardIcon = trustedStrokeIcon(
  '<path d="M4 5v14l12 -7z" /><path d="M20 5l0 14" />',
  'fm-icon-player-skip-forward',
);

/** "player-skip-back" — previous track. */
export const playerSkipBackIcon = trustedStrokeIcon(
  '<path d="M20 5v14l-12 -7z" /><path d="M4 5l0 14" />',
  'fm-icon-player-skip-back',
);

/** "arrows-shuffle" — shuffle. */
export const shuffleIcon = trustedStrokeIcon(
  '<path d="M18 4l3 3l-3 3" /><path d="M18 20l3 -3l-3 -3" /><path d="M3 7h3a5 5 0 0 1 5 5a5 5 0 0 0 5 5h5" /><path d="M21 7h-5a4.978 4.978 0 0 0 -3 1m-4 8a4.984 4.984 0 0 1 -3 1h-3" />',
  'fm-icon-shuffle',
);

/** "repeat" — repeat the queue. */
export const repeatIcon = trustedStrokeIcon(
  '<path d="M4 12v-3a3 3 0 0 1 3 -3h13m-3 -3l3 3l-3 3" /><path d="M20 12v3a3 3 0 0 1 -3 3h-13m3 3l-3 -3l3 -3" />',
  'fm-icon-repeat',
);

/** "repeat-once" — repeat the current track. */
export const repeatOnceIcon = trustedStrokeIcon(
  '<path d="M4 12v-3a3 3 0 0 1 3 -3h13m-3 -3l3 3l-3 3" /><path d="M20 12v3a3 3 0 0 1 -3 3h-13m3 3l-3 -3l3 -3" /><path d="M11 11l1 -1v4" />',
  'fm-icon-repeat-once',
);

/** "volume" — audible. */
export const volumeIcon = trustedStrokeIcon(
  '<path d="M15 8a5 5 0 0 1 0 8" /><path d="M17.7 5a9 9 0 0 1 0 14" /><path d="M6 15h-2a1 1 0 0 1 -1 -1v-4a1 1 0 0 1 1 -1h2l3.5 -4.5a.8 .8 0 0 1 1.5 .5v14a.8 .8 0 0 1 -1.5 .5l-3.5 -4.5" />',
  'fm-icon-volume',
);

/** "volume-off" — muted. */
export const volumeOffIcon = trustedStrokeIcon(
  '<path d="M15 8a5 5 0 0 1 1.912 4.934m-1.377 2.602a5 5 0 0 1 -.535 .464" /><path d="M17.7 5a9 9 0 0 1 2.362 11.086m-1.676 2.299a9 9 0 0 1 -.686 .615" /><path d="M9.069 5.054l.431 -.554a.8 .8 0 0 1 1.5 .5v2m0 4v8a.8 .8 0 0 1 -1.5 .5l-3.5 -4.5h-2a1 1 0 0 1 -1 -1v-4a1 1 0 0 1 1 -1h2l1.294 -1.664" /><path d="M3 3l18 18" />',
  'fm-icon-volume-off',
);

/** "eye" — reveal something hidden, such as the wording a prompt is sent with. */
export const eyeIcon = trustedStrokeIcon(
  '<path d="M10 12a2 2 0 1 0 4 0a2 2 0 0 0 -4 0" /><path d="M21 12c-2.4 4 -5.4 6 -9 6c-3.6 0 -6.6 -2 -9 -6c2.4 -4 5.4 -6 9 -6c3.6 0 6.6 2 9 6" />',
  'fm-icon-eye',
);

/** "arrows-maximize" — show something at its full size. */
export const arrowsMaximizeIcon = trustedStrokeIcon(
  '<path d="M16 4l4 0l0 4" /><path d="M14 10l6 -6" /><path d="M8 20l-4 0l0 -4" /><path d="M4 20l6 -6" /><path d="M16 20l4 0l0 -4" /><path d="M14 14l6 6" /><path d="M8 4l-4 0l0 4" /><path d="M4 4l6 6" />',
  'fm-icon-arrows-maximize',
);

/** "arrows-minimize" — fit something into the space it has. */
export const arrowsMinimizeIcon = trustedStrokeIcon(
  '<path d="M5 9l4 0l0 -4" /><path d="M3 3l6 6" /><path d="M5 15l4 0l0 4" /><path d="M3 21l6 -6" /><path d="M19 9l-4 0l0 -4" /><path d="M15 9l6 -6" /><path d="M19 15l-4 0l0 4" /><path d="M15 15l6 6" />',
  'fm-icon-arrows-minimize',
);

export const downloadIcon = trustedStrokeIcon(
  '<path d="M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2 -2v-2" /><path d="M7 11l5 5l5 -5" /><path d="M12 4l0 12" />',
  'fm-icon-download',
);

/** "lock-password" — changes the vault's master password (task 0556). */
export const passwordIcon = trustedStrokeIcon(
  '<path d="M5 13a2 2 0 0 1 2 -2h10a2 2 0 0 1 2 2v6a2 2 0 0 1 -2 2h-10a2 2 0 0 1 -2 -2l0 -6" /><path d="M8 11v-4a4 4 0 1 1 8 0v4" /><path d="M15 16h.01" /><path d="M12.01 16h.01" /><path d="M9.02 16h.01" />',
  'fm-icon-lock-password',
);

/** "file-import" — brings secrets into the vault (task 0558). */
export const fileImportIcon = trustedStrokeIcon(
  '<path d="M14 3v4a1 1 0 0 0 1 1h4" /><path d="M5 13v-8a2 2 0 0 1 2 -2h7l5 5v11a2 2 0 0 1 -2 2h-5.5" /><path d="M2 19h7" /><path d="M6 16l3 3l-3 3" />',
  'fm-icon-file-import',
);

/** "bolt" — act without asking (the chat's auto-approve). */
export const boltIcon = trustedStrokeIcon(
  '<path d="M13 3l0 7l6 0l-8 11l0 -7l-6 0l8 -11" />',
  'fm-icon-bolt',
);

/** "file-text" — a file's contents. */
export const fileTextIcon = trustedStrokeIcon(
  '<path d="M14 3v4a1 1 0 0 0 1 1h4" /><path d="M17 21h-10a2 2 0 0 1 -2 -2v-14a2 2 0 0 1 2 -2h7l5 5v11a2 2 0 0 1 -2 2z" /><path d="M9 9l1 0" /><path d="M9 13l6 0" /><path d="M9 17l6 0" />',
  'fm-icon-file-text',
);

/** "arrow-back-up" — rewind: drop the messages from here on. */
export const arrowBackUpIcon = trustedStrokeIcon(
  '<path d="M9 14l-4 -4l4 -4" /><path d="M5 10h11a4 4 0 1 1 0 8h-1" />',
  'fm-icon-arrow-back-up',
);

/** "bulb" — remember this: keep a lesson from an answer (task 0410). */
export const tablerBulbIcon = trustedStrokeIcon(
  '<path d="M3 12h1m8 -9v1m8 8h1m-15.4 -6.4l.7 .7m12.1 -.7l-.7 .7" /><path d="M9 16a5 5 0 1 1 6 0a3.5 3.5 0 0 0 -1 3a2 2 0 0 1 -4 0a3.5 3.5 0 0 0 -1 -3" /><path d="M9.7 17l4.6 0" />',
  'fm-icon-bulb',
);

/** "copy" — copies the message text. */
export const tablerCopyIcon = trustedStrokeIcon(
  '<path d="M7 9.667a2.667 2.667 0 0 1 2.667 -2.667h8.666a2.667 2.667 0 0 1 2.667 2.667v8.666a2.667 2.667 0 0 1 -2.667 2.667h-8.666a2.667 2.667 0 0 1 -2.667 -2.667l0 -8.666" />' +
    '<path d="M4.012 16.737a2.005 2.005 0 0 1 -1.012 -1.737v-10c0 -1.1 .9 -2 2 -2h10c.75 0 1.158 .385 1.5 1" />',
  'fm-icon-copy-tabler',
);

/** "arrow-bear-left-2" — forks the conversation from a message. */
export const arrowBearLeft2Icon = trustedStrokeIcon(
  '<path d="M9 3h-5v5" />' +
    '<path d="M4 3l7.536 7.536a5 5 0 0 1 1.464 3.534v6.93" />' +
    '<path d="M20 5l-4.5 4.5" />',
  'fm-icon-arrow-bear-left-2',
);

/** "caret-left" (filled) — previous match. */
export const caretLeftIcon = trustedStrokeIcon(
  '<path d="M14 6l-6 6l6 6v-12" />',
  'fm-icon-caret-left',
  true,
);

/** "caret-right" (filled) — next match. */
export const caretRightIcon = trustedStrokeIcon(
  '<path d="M10 18l6 -6l-6 -6v12" />',
  'fm-icon-caret-right',
  true,
);

/** "list" with bullets — select every match. */
export const listDotsIcon = trustedStrokeIcon(
  '<path d="M9 6h11" /><path d="M9 12h11" /><path d="M9 18h11" /><path d="M5 6v.01" /><path d="M5 12v.01" /><path d="M5 18v.01" />',
  'fm-icon-list-dots',
);

/** "letter-case" — match case toggle. */
export const letterCaseIcon = trustedStrokeIcon(
  '<path d="M14 15.5a3.5 3.5 0 1 0 7 0a3.5 3.5 0 1 0 -7 0" /><path d="M3 19v-10.5a3.5 3.5 0 0 1 7 0v10.5" /><path d="M3 13h7" /><path d="M21 12v7" />',
  'fm-icon-letter-case',
);

/** "regex" — regular expression toggle. */
export const regexIcon = trustedStrokeIcon(
  '<path d="M17 3v10" /><path d="M12.5 5.5l9 5" /><path d="M21.5 5.5l-9 5" /><path d="M3 17h2v4h-2z" />',
  'fm-icon-regex',
);

/** "ab" between underline brackets — whole word toggle. */
export const wholeWordIcon = trustedStrokeIcon(
  '<path d="M3 17v3h18v-3" /><path d="M4.5 12.5a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0 -5 0" /><path d="M9.5 10v5" /><path d="M13 6v9" /><path d="M13 12.5a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0 -5 0" />',
  'fm-icon-whole-word',
);

/** "replace" — replace the current match. */
export const replaceIcon = trustedStrokeIcon(
  '<path d="M3 3m0 1a1 1 0 0 1 1 -1h4a1 1 0 0 1 1 1v4a1 1 0 0 1 -1 1h-4a1 1 0 0 1 -1 -1z" /><path d="M15 15m0 1a1 1 0 0 1 1 -1h4a1 1 0 0 1 1 1v4a1 1 0 0 1 -1 1h-4a1 1 0 0 1 -1 -1z" /><path d="M21 11v-3a2 2 0 0 0 -2 -2h-6l3 3m0 -6l-3 3" /><path d="M3 13v3a2 2 0 0 0 2 2h6l-3 -3m0 6l3 -3" />',
  'fm-icon-replace',
);

/** Two opposing arrows — replace every match. */
export const replaceAllIcon = trustedStrokeIcon(
  '<path d="M4 7h14l-3 -3m0 6l3 -3" /><path d="M20 17h-14l3 -3m0 6l-3 -3" />',
  'fm-icon-replace-all',
);

/** Lines that wrap back onto the next row — soft line wrapping toggle. */
export const textWrapIcon = trustedStrokeIcon(
  '<path d="M4 6l16 0" /><path d="M4 18l5 0" /><path d="M4 12h13a3 3 0 0 1 0 6h-4l2 -2m0 4l-2 -2" />',
  'fm-icon-text-wrap',
);

/** A floppy disk — save. */
export const deviceFloppyIcon = trustedStrokeIcon(
  '<path d="M6 4h10l4 4v10a2 2 0 0 1 -2 2h-12a2 2 0 0 1 -2 -2v-12a2 2 0 0 1 2 -2" /><path d="M10 14a2 2 0 1 0 4 0a2 2 0 1 0 -4 0" /><path d="M14 4l0 4l-6 0l0 -4" />',
  'fm-icon-device-floppy',
);

/** "lock-password" — the vault (task 0555). */
export const lockIcon = trustedStrokeIcon(
  '<path d="M5 13a2 2 0 0 1 2 -2h10a2 2 0 0 1 2 2v6a2 2 0 0 1 -2 2h-10a2 2 0 0 1 -2 -2v-6z" /> <path d="M8 11v-4a4 4 0 1 1 8 0v4" /> <path d="M15 16h.01" /><path d="M12.01 16h.01" /><path d="M9.02 16h.01" />',
  'fm-icon-lock-password',
);

/** "apps" — a section of the vault (task 0555). */
export const appsIcon = trustedStrokeIcon(
  '<path d="M4 4h6v6h-6z" /><path d="M14 4h6v6h-6z" /><path d="M4 14h6v6h-6z" /><path d="M14 14h6v6h-6z" />',
  'fm-icon-apps',
);

/** "key" — a section of the vault (task 0555). */
export const keyIcon = trustedStrokeIcon(
  '<path d="M16.555 3.843l3.602 3.602a2.877 2.877 0 0 1 0 4.069l-2.643 2.643a2.877 2.877 0 0 1 -4.069 0l-.301 -.301l-6.558 6.558a2 2 0 0 1 -1.239 .578l-.175 .008h-1.172a1 1 0 0 1 -.993 -.883l-.007 -.117v-1.172a2 2 0 0 1 .467 -1.284l.119 -.13l.414 -.414h2v-2h2v-2l2.144 -2.144l-.301 -.301a2.877 2.877 0 0 1 0 -4.069l2.643 -2.643a2.877 2.877 0 0 1 4.069 0z" /><path d="M15 9h.01" />',
  'fm-icon-key',
);

/** "clock-code" — a section of the vault (task 0555). */
export const clockIcon = trustedStrokeIcon(
  '<path d="M3 12a9 9 0 1 0 18 0a9 9 0 0 0 -18 0" /><path d="M12 7v5l3 3" />',
  'fm-icon-clock-code',
);

/** "wifi" — a section of the vault (task 0555). */
export const wifiIcon = trustedStrokeIcon(
  '<path d="M12 18l.01 0" /><path d="M9.172 15.172a4 4 0 0 1 5.656 0" /><path d="M6.343 12.343a8 8 0 0 1 11.314 0" /><path d="M3.515 9.515c4.686 -4.687 12.284 -4.687 17 0" />',
  'fm-icon-wifi',
);

/** "terminal" — a section of the vault (task 0555). */
export const terminalIcon = trustedStrokeIcon(
  '<path d="M5 7l5 5l-5 5" /><path d="M12 19l7 0" />',
  'fm-icon-terminal',
);

/** "credit-card" — a section of the vault (task 0555). */
export const creditCardIcon = trustedStrokeIcon(
  '<path d="M3 8a3 3 0 0 1 3 -3h12a3 3 0 0 1 3 3v8a3 3 0 0 1 -3 3h-12a3 3 0 0 1 -3 -3l0 -8" /><path d="M3 10l18 0" /><path d="M7 15l.01 0" /><path d="M11 15l2 0" />',
  'fm-icon-credit-card',
);

/** "note" — a section of the vault (task 0555). */
export const noteIcon = trustedStrokeIcon(
  '<path d="M13 20l7 -7" /><path d="M13 20v-6a1 1 0 0 1 1 -1h6v-7a2 2 0 0 0 -2 -2h-12a2 2 0 0 0 -2 2v12a2 2 0 0 0 2 2h7" />',
  'fm-icon-note',
);
