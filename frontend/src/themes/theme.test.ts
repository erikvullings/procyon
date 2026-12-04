import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { THEMES } from './theme-registry';

const ALL_THEMES = Object.values(THEMES);
const ALL_COLOURS = ALL_THEMES.map((theme) => theme.colours);

const themeCss = readFileSync(join(process.cwd(), 'src/themes/theme.css'), 'utf8');
const materializedCss = readFileSync(
  join(process.cwd(), 'src/themes/mithril-materialized-procyon.css'),
  'utf8',
);
const directoryTableCss = readFileSync(
  join(process.cwd(), 'src/features/directory-table/directory-table.css'),
  'utf8',
);
const directoryGridCss = readFileSync(
  join(process.cwd(), 'src/features/directory-table/directory-grid.css'),
  'utf8',
);
const paneCss = readFileSync(join(process.cwd(), 'src/features/panes/pane.css'), 'utf8');
const fileViewerCss = readFileSync(
  join(process.cwd(), 'src/features/preview/file-viewer.css'),
  'utf8',
);
const connectionEditorCss = readFileSync(
  join(process.cwd(), 'src/features/connections/connection-editor.css'),
  'utf8',
);
const diagnosticsCss = readFileSync(
  join(process.cwd(), 'src/features/diagnostics/diagnostics-view.css'),
  'utf8',
);
const sessionTokenGateCss = readFileSync(
  join(process.cwd(), 'src/app/session-token-gate.css'),
  'utf8',
);

const REQUIRED_TOKENS = [
  '--fm-background',
  '--fm-surface',
  '--fm-surface-elevated',
  '--fm-text',
  '--fm-text-muted',
  '--fm-border',
  '--fm-accent',
  '--fm-default-folder-icon',
  '--fm-selection',
  '--fm-selection-inactive',
  '--fm-hover',
  '--fm-error',
  '--fm-warning',
  '--fm-success',
  '--fm-cursor-row-background',
  '--fm-tab-inactive-background',
  '--fm-row-height',
  '--fm-header-height',
  '--fm-font-family',
  '--fm-font-size',
  '--fm-type-body',
  '--fm-type-heading',
  '--fm-type-label',
  '--fm-type-title',
  '--fm-radius',
  '--fm-shadow',
] as const;

function themeBlock(selector: RegExp): string {
  const block = themeCss.match(selector)?.[1];
  if (block === undefined) {
    throw new Error(`theme block ${selector.source} was not found`);
  }
  return block;
}

function tokenValue(colours: Readonly<Record<string, string>>, token: string): string {
  const value = colours[token];
  if (value === undefined || !/^#[\da-f]{6}$/i.test(value)) {
    throw new Error(`${token} is not a six-digit hex colour`);
  }
  return value;
}

function relativeLuminance(hex: string): number {
  if (!/^#[\da-f]{6}$/i.test(hex)) {
    throw new Error(`invalid colour ${hex}`);
  }
  const linearChannel = (offset: number): number => {
    const channel = Number.parseInt(hex.slice(offset, offset + 2), 16) / 255;
    return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * linearChannel(1) + 0.7152 * linearChannel(3) + 0.0722 * linearChannel(5);
}

function contrastRatio(foreground: string, background: string): number {
  const foregroundLuminance = relativeLuminance(foreground);
  const backgroundLuminance = relativeLuminance(background);
  const lighter = Math.max(foregroundLuminance, backgroundLuminance);
  const darker = Math.min(foregroundLuminance, backgroundLuminance);
  return (lighter + 0.05) / (darker + 0.05);
}

describe('theme stylesheet', () => {
  it('presents clipboard and drop warnings as padded, dismissible overlays without resizing panes', () => {
    expect(themeCss).toMatch(
      /\.fm-clipboard-message\s*\{[^}]*position:\s*fixed;[^}]*padding:\s*8px 8px 8px 12px;[^}]*background:\s*var\(--fm-surface-elevated\)/s,
    );
    expect(themeCss).toMatch(/\.fm-app-shell \.fm-clipboard-dismiss\.btn-flat:focus-visible\s*\{/);
  });

  it('shows one solid focus treatment for dialog actions', () => {
    const focus = materializedCss.match(
      /\.fm-app-shell\[data-mm-preset=["']compact-minimal["']\][^{]*button\.btn-flat:focus\s*\{([^}]*)\}/,
    )?.[1];
    expect(focus).toContain('background: var(--fm-accent)');
    expect(focus).toContain('color: var(--fm-surface)');
    expect(focus).toContain('font-weight: 600');
    expect(focus).toContain('outline: none');
  });

  it('optically aligns compact checkbox labels with their controls', () => {
    const checkbox = materializedCss.match(
      /\.fm-app-shell\[data-mm-preset=["']compact-minimal["']\]\s+input\[type=["']checkbox["']\]\s*\+\s*span:not\(\.lever\)\s*\{([^}]*)\}/,
    )?.[1];
    expect(checkbox).toContain('line-height: 16px');
    const focusedCheckbox = materializedCss.match(
      /\.fm-app-shell\[data-mm-preset=["']compact-minimal["']\]\s+input\[type=["']checkbox["']\]:focus\s*\+\s*span:not\(\.lever\)\s*\{([^}]*)\}/,
    )?.[1];
    expect(focusedCheckbox).toContain('font-weight: 600');
  });

  it('contains long operation source previews within their card', () => {
    expect(themeBlock(/\.fm-operation\s*\{([^}]*)\}/)).toContain('flex-direction: column');
    expect(themeBlock(/\.fm-operation\s*\{([^}]*)\}/)).toContain('overflow: hidden');
    expect(themeBlock(/\.fm-operation-summary\s*\{([^}]*)\}/)).toContain('flex-wrap: wrap');
    expect(themeBlock(/\.fm-operation-source-preview\s*\{([^}]*)\}/)).toContain('min-width: 0');
    expect(themeBlock(/\.fm-operation-source-preview\s*\{([^}]*)\}/)).toContain(
      'overflow-wrap: anywhere',
    );
  });

  it('aligns operation card headers and controls across uneven content', () => {
    expect(themeBlock(/\.fm-operation-list\s*\{([^}]*)\}/)).toContain('align-items: stretch');
    expect(themeBlock(/\.fm-operation-controls\s*\{([^}]*margin-top[^}]*)\}/)).toContain(
      'margin-top: auto',
    );
  });

  it('keeps the Operations Centre close control fixed at its top-right edge', () => {
    expect(themeBlock(/\.fm-operation-centre\s*\{([^}]*border-top[^}]*)\}/)).toContain(
      'position: relative',
    );
    const sharedControls = themeBlock(
      /\.fm-operation-centre-close,\s*\.fm-operation-centre-show-all\s*\{([^}]*)\}/,
    );
    expect(sharedControls).toContain('position: absolute');
    expect(sharedControls).toContain('right: 0.25rem');
    const close = themeBlock(/\.fm-operation-centre-close\s*\{([^}]*)\}/);
    expect(close).toContain('top: 0.25rem');
  });

  it('defines every file-manager design token', () => {
    for (const token of REQUIRED_TOKENS) {
      const inRegistry = token in THEMES.light.colours && token in THEMES.dark.colours;
      expect(inRegistry || themeCss.includes(`${token}:`)).toBe(true);
    }
  });

  it('uses the shared compact type floor for functional labels', () => {
    expect(themeCss).toContain('--fm-type-label: max(0.92rem, 12px)');
    for (const stylesheet of [
      themeCss,
      materializedCss,
      directoryTableCss,
      connectionEditorCss,
      diagnosticsCss,
      sessionTokenGateCss,
    ]) {
      expect(stylesheet).not.toMatch(/font-size:\s*0\.75(?:r?em)/);
    }
  });

  it('provides explicit light and dark themes plus a system-dark fallback', () => {
    expect(THEMES.light.base).toBe('light');
    expect(THEMES.dark.base).toBe('dark');
    expect(THEMES.solarizedLight.base).toBe('light');
  });

  it('keeps syntax colors legible on the editor selection in every theme', () => {
    for (const block of ALL_COLOURS) {
      const selection = tokenValue(block, '--fm-editor-selection');
      for (const token of [
        '--fm-text',
        '--fm-text-muted',
        '--fm-accent',
        '--fm-success',
        '--fm-warning',
        '--fm-error',
      ]) {
        expect(contrastRatio(tokenValue(block, token), selection)).toBeGreaterThanOrEqual(4.5);
      }
    }
  });

  it('maps mithril-materialized theme variables to file-manager tokens', () => {
    const mappings = [
      '--mm-primary-color: var(--fm-accent)',
      '--mm-background-color: var(--fm-background)',
      '--mm-surface-color: var(--fm-surface)',
      '--mm-modal-background: var(--fm-surface-elevated)',
      '--mm-text-primary: var(--fm-text)',
      '--mm-text-secondary: var(--fm-text-muted)',
      '--mm-border-color: var(--fm-border)',
      '--mm-error-color: var(--fm-error)',
    ] as const;

    for (const theme of ALL_THEMES) {
      for (const mapping of mappings) {
        const [name, value] = mapping.split(': ');
        expect(theme.materialized[name as keyof typeof theme.materialized]).toBe(value);
      }
    }
  });

  it('keeps delete-workspace modal controls inside its compact surface', () => {
    expect(themeCss).toMatch(
      /\.modal\.fm-delete-workspace-modal\s*>\s*button\.mm-modal-close-button\s*\{[^}]*top:\s*0\.25rem[^}]*right:\s*0\.25rem/s,
    );
    expect(themeCss).toMatch(
      /\.modal\.fm-delete-workspace-modal\s+\.modal-footer\s*\{[^}]*box-sizing:\s*border-box[^}]*display:\s*flex[^}]*justify-content:\s*flex-end[^}]*gap:\s*0\.5rem/s,
    );
  });

  it('shows destructive focused dialog actions with the shared solid error treatment', () => {
    expect(materializedCss).toMatch(
      /button\.btn-flat\[data-destructive=["']true["']\]:focus,[^{]*button\.fm-permanent-delete-confirm:focus\s*\{[^}]*background:\s*var\(--fm-error\)[^}]*color:\s*var\(--fm-surface\)/s,
    );
  });

  it('densifies the mithril-materialized controls used by the application', () => {
    for (const selector of [
      '.modal',
      '.btn',
      '.btn-flat',
      '.input-field',
      '.switch',
      '.select-wrapper',
    ]) {
      expect(materializedCss).toContain(selector);
    }
    expect(materializedCss).toContain('var(--fm-row-height)');
  });

  it('keeps context-menu rows on the compact structural rhythm', () => {
    const item = themeBlock(/\.fm-context-menu-item\s*\{([^}]*)\}/);
    expect(item).toContain('box-sizing: border-box');
    expect(item).toContain('min-height: var(--fm-header-height)');
    expect(item).toContain('padding: 2px 8px');
    expect(item).toContain('line-height: 1.15');
  });

  it('tunes mithril-materialized form chrome to match the Procyon layout', () => {
    expect(materializedCss).toContain('.input-field > label');
    expect(materializedCss).toContain('input[type="number"]::-webkit-inner-spin-button');
    expect(materializedCss).toContain('.switch label span:not(.lever)');
    expect(materializedCss).toContain('.modal.fm-find-files-modal > button.modal-close');
    expect(materializedCss).toContain('.dropdown-content li.selected');
    expect(materializedCss).toContain(
      '[data-theme="dark"] .fm-app-shell .select-wrapper .dropdown-content li.active',
    );
    expect(materializedCss).toMatch(
      /\.fm-app-shell\s+input\[type="text"\]:not\(\.browser-default\)\s*\{[^}]*padding-inline:\s*var\(--fm-control-padding-inline\)/s,
    );
    expect(themeCss).toMatch(
      /\.fm-shortcuts-help-controls\s*\{[^}]*grid-template-columns:\s*repeat\(2,\s*minmax\(0,\s*1fr\)\)/s,
    );
    expect(themeCss).toMatch(
      /\.fm-shortcuts-help-list\s*\{[^}]*min-height:\s*0[^}]*overflow-y:\s*auto/s,
    );
    expect(themeCss).toMatch(
      /\.fm-shortcuts-help-table\s+td\s*\{[^}]*padding:\s*0\.2rem\s+0\.4rem/s,
    );
    expect(materializedCss).toContain('position: static');
    expect(materializedCss).toContain('input[type="number"]::-webkit-inner-spin-button');
    expect(materializedCss).toMatch(
      /\.input-field input\[type="number"\]\s*\{[^}]*padding-right:\s*1\.75rem/s,
    );
    expect(materializedCss).toMatch(
      /\.select-wrapper button\.select-dropdown\s*\{[^}]*-webkit-text-fill-color:\s*currentColor/s,
    );
    expect(themeCss).toMatch(
      /\.fm-semantic-field \.fm-semantic-number-input\s*\{[^}]*padding-inline:\s*var\(--fm-control-padding-inline\)/s,
    );
  });

  it('sizes every form control from the shared control tokens', () => {
    for (const token of [
      '--fm-control-height: var(--fm-header-height)',
      '--fm-control-height-dense: var(--fm-row-height)',
      '--fm-radius-control: 2px',
      '--fm-type-label: max(0.92rem, 12px)',
    ]) {
      expect(themeCss).toContain(token);
    }
    // The preset's own control variables resolve to Procyon tokens, so mm fields, selects and
    // buttons cannot drift from hand-written ones.
    expect(materializedCss).toMatch(
      /\.fm-app-shell\[data-mm-preset="compact-minimal"\]\s*\{[^}]*--mm-control-height:\s*var\(--fm-control-height\)[^}]*--mm-control-font-size:\s*var\(--fm-type-body\)/s,
    );
    expect(materializedCss).toMatch(/--mm-switch-checked-thumb:\s*var\(--fm-accent\)/);
  });

  it('keeps raw type sizes and radii out of feature styles', () => {
    const stylesheets = [themeCss, materializedCss, fileViewerCss];
    for (const css of stylesheets) {
      const declarations = css
        .split('\n')
        .map((line) => line.trim())
        .filter((line) => !line.startsWith('--'));
      // Nothing below the 12px label floor: sub-1rem sizes go through --fm-type-label.
      expect(declarations.filter((line) => /^font-size:\s*0\.[0-8]\d*rem;/.test(line))).toEqual([]);
      expect(
        declarations.filter((line) => /^border-radius:\s*(2px|4px|0\.25rem|999px);/.test(line)),
      ).toEqual([]);
    }
  });

  it('removes transitions and animations when reduced motion is requested', () => {
    expect(themeCss).toMatch(
      /@media \(prefers-reduced-motion: reduce\)[\s\S]*transition-duration:\s*0\.01ms/,
    );
    expect(themeCss).toMatch(
      /@media \(prefers-reduced-motion: reduce\)[\s\S]*animation-duration:\s*0\.01ms/,
    );
  });

  it('limits button feedback to brief hover/focus surfaces and instant disabled states', () => {
    expect(materializedCss).toMatch(
      /:is\(\.fm-app-shell, \.fm-session-token-gate\) :is\(button, \[role="button"\]\)\s*\{\s*transition:\s*background-color 120ms ease-out,\s*box-shadow 120ms ease-out;/,
    );
    expect(materializedCss).toMatch(
      /:is\(\.fm-app-shell, \.fm-session-token-gate\)\s+:is\(button:disabled, \[role="button"\]\[aria-disabled="true"\]\)\s*\{\s*transition:\s*none;/,
    );
    expect(themeCss).not.toMatch(/\.fm-basket-actions button\.btn-flat\s*\{[^}]*transition:/);
  });

  it('keeps busy action labels at normal text contrast instead of disabled grey', () => {
    const busyRule = materializedCss.match(
      /button\.fm-busy-button\[aria-busy="true"\]:is\(:disabled, :not\(:disabled\)\)\s*\{([^}]*)\}/,
    )?.[1];
    expect(busyRule).toMatch(/color:\s*var\(--fm-text\)\s*!important/);
    expect(busyRule).toMatch(/background-color:\s*var\(--fm-hover\)\s*!important/);
    expect(busyRule).toMatch(/opacity:\s*1\s*!important/);
    expect(busyRule).toMatch(/pointer-events:\s*none/);
    expect(materializedCss).toMatch(
      /@media \(prefers-reduced-motion: no-preference\)\s*\{\s*button\.fm-busy-button\[aria-busy="true"\]::before\s*\{\s*animation:/,
    );

    const themes = ALL_COLOURS;
    for (const theme of themes) {
      expect(
        contrastRatio(tokenValue(theme, '--fm-text'), tokenValue(theme, '--fm-hover')),
      ).toBeGreaterThanOrEqual(4.5);
    }
  });

  it('meets WCAG AA for text on surfaces and both selection states', () => {
    const themes = ALL_COLOURS;

    for (const theme of themes) {
      const text = tokenValue(theme, '--fm-text');
      for (const backgroundToken of ['--fm-surface', '--fm-selection', '--fm-selection-inactive']) {
        expect(contrastRatio(text, tokenValue(theme, backgroundToken))).toBeGreaterThanOrEqual(4.5);
      }
    }
  });

  it('keeps search highlights readable: both states against their text and the page', () => {
    for (const theme of ALL_COLOURS) {
      const text = tokenValue(theme, '--fm-search-highlight-text');
      for (const token of ['--fm-search-highlight', '--fm-search-highlight-active']) {
        expect(contrastRatio(text, tokenValue(theme, token))).toBeGreaterThanOrEqual(4.5);
      }
    }
  });

  it('keeps the default folder glyph distinct and readable in light and dark themes', () => {
    const light = THEMES.light.colours;
    const dark = THEMES.dark.colours;
    for (const theme of [light, dark]) {
      const folder = tokenValue(theme, '--fm-default-folder-icon');
      expect(folder).not.toBe(tokenValue(theme, '--fm-text-muted'));
      for (const background of ['--fm-surface', '--fm-hover', '--fm-selection']) {
        expect(contrastRatio(folder, tokenValue(theme, background))).toBeGreaterThanOrEqual(3);
      }
    }
    expect(themeCss).toMatch(
      /\.fm-icon\.fm-default-folder-icon\s*\{\s*color:\s*var\(--fm-default-folder-icon\)/,
    );
    expect(directoryTableCss).not.toMatch(/\.fm-icon-folder\s*\{/);
    expect(directoryGridCss).not.toMatch(/\.fm-icon-folder\s*\{/);
  });

  it('keeps a marked name readable on the cursor fill in every theme', () => {
    for (const theme of ALL_THEMES) {
      expect(
        contrastRatio(
          tokenValue(theme.colours, '--fm-cursor-selected-row-text'),
          tokenValue(theme.colours, '--fm-cursor-row-background'),
        ),
        theme.id,
      ).toBeGreaterThanOrEqual(4.5);
    }
  });

  it('keeps the cursor row label readable on its dark-blue highlight', () => {
    const themes = ALL_COLOURS;

    for (const theme of themes) {
      expect(
        contrastRatio(
          tokenValue(theme, '--fm-cursor-row-text'),
          tokenValue(theme, '--fm-cursor-row-background'),
        ),
      ).toBeGreaterThanOrEqual(4.5);
    }
  });

  it('uses subtle selection backgrounds and a distinct brighter cursor highlight', () => {
    expect(themeCss).not.toMatch(/(?:^|\n)\.fm-selected-row\s*\{/);
    expect(themeCss).not.toMatch(/(?:^|\n)\.fm-cursor-row\s*\{/);
    // The filled/tinted treatment additionally requires `:focus-within` (task 0139 follow-up):
    // an "active" pane that lost real DOM focus to the directory-tree sidebar falls through to
    // the unconditional box-shadow-only rule below instead.
    // Marked names are amber in both panes; only the focused active pane adds the wash.
    expect(themeCss).toMatch(
      /(?:^|\n)\.fm-selected-row \.fm-entry-name\s*\{[^}]*color:\s*var\(--fm-selected-row-text\)/s,
    );
    expect(themeCss).toMatch(
      /\.fm-pane\[data-active="true"\]:focus-within\s+\.fm-selected-row\s*\{[^}]*background:[^}]*42%/s,
    );
    expect(themeCss).toMatch(
      /\.fm-pane\[data-active="true"\]:focus-within\s+\.fm-cursor-row:not\(\.fm-selected-row\)\s*\{[^}]*background-color:\s*var\(--fm-cursor-row-background\)[^}]*color:\s*var\(--fm-cursor-row-text\)/s,
    );
    expect(themeCss).toMatch(
      /\.fm-pane\[data-active="true"\]:focus-within\s+\.fm-cursor-row\s+:is\([^)]*\.fm-entry-icon[^)]*\.fm-entry-name[^)]*\.fm-directory-modified[^)]*\.fm-search-result-parent[^)]*\)\s*\{[^}]*color:\s*inherit/s,
    );
    // The cursor row keeps a distinctive outline even when it's also marked, so the mark's amber
    // text color (above) isn't washed out by the cursor's own background/text override - and,
    // unlike the fill rules above, this one is deliberately not gated on `:focus-within`, so the
    // cursor position stays visible in a pane that lost focus to the tree sidebar.
    expect(themeCss).toMatch(
      /\.fm-pane\[data-active="true"\]\s+\.fm-cursor-row\s*\{[^}]*box-shadow:[^}]*var\(--fm-cursor-row-background\)/s,
    );
    // Unfocused active pane adds accent text; the inactive pane gets a neutral outline only.
    expect(themeCss).toMatch(
      /\.fm-pane\[data-active="true"\]:not\(:focus-within\)\s+\.fm-cursor-row:not\(\.fm-selected-row\)\s+:is\([^)]*\.fm-entry-name[^)]*\)\s*\{[^}]*color:\s*var\(--fm-accent\)/s,
    );
    expect(themeCss).toMatch(
      /\.fm-pane:not\(\[data-active="true"\]\)\s+\.fm-cursor-row\s*\{[^}]*box-shadow:\s*inset 0 0 0 1px var\(--fm-text-muted\)/s,
    );
    expect(themeCss).not.toMatch(
      /\.fm-pane:not\(\[data-active="true"\]\)[^{]*\.fm-cursor-row[^{]*\{[^}]*var\(--fm-accent\)/s,
    );
    expect(themeCss).toMatch(
      /\.fm-pane\[data-active="true"\]:focus-within\s+\.fm-cursor-row\.fm-selected-row\s*\{[^}]*background-color:\s*var\(--fm-cursor-row-background\)[^}]*color:\s*var\(--fm-cursor-row-text\)/s,
    );
    expect(themeCss).toMatch(
      /\[data-theme="dark"\][^}]*\.fm-pane\[data-active="true"\]:focus-within[^}]*\.fm-selected-row:not\(\.fm-cursor-row\)\s*\{[^}]*background:/s,
    );
  });

  it('uses the same four-pixel-taller height for headers and the function-key footer', () => {
    const functionBar = themeBlock(/\.fm-function-key-bar\s*\{([^}]*justify-content[^}]*)\}/);
    const tabs = paneCss.match(/\.fm-pane-tabs\s*\{([^}]*display:\s*flex[^}]*)\}/s)?.[1];
    const tab = paneCss.match(/\.fm-pane-tab\s*\{([^}]*)\}/s)?.[1];

    expect(themeCss).toContain('--fm-header-height: calc(var(--fm-row-height) + 4px)');
    expect(functionBar).toContain('min-height: var(--fm-header-height)');
    expect(functionBar).toContain('padding-block: 2px');
    expect(tabs).toContain('box-sizing: border-box');
    expect(tabs).toContain('height: var(--fm-header-height)');
    expect(tab).toContain('height: var(--fm-header-height)');
  });

  it('paints the file list gutter like its rows, so no theme shows a distinct scrollbar strip', () => {
    expect(directoryTableCss).toMatch(
      /\.fm-directory-viewport\s*\{[^}]*background:\s*linear-gradient\(\s*var\(--fm-directory-row-base, transparent\)[^}]*var\(--fm-surface\)/s,
    );
    expect(directoryTableCss).toMatch(
      /\.fm-directory-viewport::-webkit-scrollbar-track\s*\{[^}]*background:\s*transparent/s,
    );
  });

  it('aligns breadcrumb text and pane actions to one compact row geometry', () => {
    expect(paneCss).toMatch(
      /\.fm-breadcrumb,\s*\.fm-path-editor\s*\{[^}]*display:\s*flex[^}]*align-items:\s*center/s,
    );
    expect(paneCss).toMatch(
      /\.fm-breadcrumb-row\s+:is\([^)]*\.fm-pane-tab-new[^)]*\.fm-pane-view-mode[^)]*\.fm-pane-tab-favourites[^)]*\)\s*\{[^}]*width:\s*var\(--fm-row-height\) !important[^}]*height:\s*var\(--fm-row-height\) !important/s,
    );
    expect(paneCss).toMatch(
      /\.fm-breadcrumb-row\s+:is\([^)]*\.fm-pane-view-mode[^)]*\)\s+\.fm-icon\s*\{[^}]*width:\s*16px[^}]*height:\s*16px[^}]*transform:\s*none/s,
    );
    // The row centres its children; a per-segment nudge would offset the text from the buttons.
    expect(paneCss).not.toMatch(
      /\.fm-breadcrumb-segment,\s*\.fm-breadcrumb-scheme,\s*\.fm-path-input\s*\{[^}]*transform:\s*translateY\(-2px\)/s,
    );
    expect(paneCss).toMatch(/\.fm-breadcrumb-row\s*\{[^}]*padding-inline-end:\s*0\.25rem/s);
  });

  it('keeps the command toolbar at header height with full-contrast icons', () => {
    const toolbar = themeBlock(/\.fm-workspace-toolbar\s*\{([^}]*position:\s*relative[^}]*)\}/);
    const toolbarIcons = themeBlock(/\.fm-workspace-toolbar \.fm-icon\s*\{([^}]*)\}/);

    expect(toolbar).toContain('height: var(--fm-header-height)');
    expect(toolbar).toContain('min-height: var(--fm-header-height)');
    expect(toolbar).toContain('--mm-control-height: var(--fm-header-height)');
    expect(toolbarIcons).toContain('color: var(--fm-text);');
  });

  it('aligns and groups the macOS overlay toolbar without changing other hosts', () => {
    const macToolbar = themeBlock(
      /\.fm-app-shell\[data-mac-titlebar-overlay="true"\] \.fm-workspace-toolbar\s*\{([^}]*)\}/,
    );
    const macSeparator = themeBlock(
      /\.fm-app-shell\[data-mac-titlebar-overlay="true"\] \.fm-toolbar-separator\s*\{([^}]*)\}/,
    );
    const brand = themeBlock(/\.fm-mac-toolbar-brand\s*\{([^}]*)\}/);

    expect(macToolbar).toContain('height: 28px');
    expect(macToolbar).toContain('--mm-control-height: 28px');
    expect(macToolbar).toContain('padding-left: 80px');
    expect(macToolbar).toContain('gap: 0');
    expect(macSeparator).toContain('margin-inline: 6px');
    const macButtons = themeBlock(
      /\.fm-app-shell\[data-mac-titlebar-overlay="true"\]\s+:is\([^)]*\)\s+> button\s*\{([^}]*)\}/,
    );
    expect(themeCss).toMatch(
      /\.fm-app-shell\[data-mac-titlebar-overlay="true"\]\s+:is\([^)]*\.fm-workspace-toolbar > \.fm-tooltip[^)]*\.fm-activity-anchor/,
    );
    expect(macButtons).toContain('width: 32px');
    expect(macButtons).toContain('box-sizing: border-box');
    expect(macButtons).toContain('padding-inline: 4px');
    expect(themeCss).not.toMatch(
      /\.fm-app-shell\[data-mac-titlebar-overlay="true"\] \.fm-workspace-toolbar button\s*\{/,
    );
    expect(themeCss).toMatch(
      /\.fm-app-shell\[data-mac-titlebar-overlay="true"\] \.fm-navigation-controls,\s*\.fm-app-shell\[data-mac-titlebar-overlay="true"\] \.fm-search-controls\s*\{[^}]*gap:\s*0/s,
    );
    expect(themeCss).not.toMatch(
      /\.fm-app-shell\[data-mac-titlebar-overlay="true"\] \.fm-toolbar-spacer\s*\{[^}]*order:\s*1/,
    );
    expect(brand).toContain('font-size: var(--fm-type-title)');
    const badge = themeBlock(/\.fm-mac-toolbar-icon\s*\{([^}]*)\}/);
    expect(badge).toContain('width: 16px');
    expect(badge).toContain('transform: translateY(2px)');
  });

  it('uses full touch targets for the command toolbar on coarse pointers', () => {
    expect(themeCss).toMatch(
      /@media \(pointer: coarse\)\s*\{[\s\S]*?\.fm-workspace-toolbar\s*\{[^}]*height:\s*44px[^}]*overflow-x:\s*auto[^}]*--mm-control-height:\s*44px/s,
    );
    expect(themeCss).toMatch(
      /@media \(pointer: coarse\)\s*\{[\s\S]*?\.fm-workspace-toolbar button\s*\{[^}]*width:\s*44px !important[^}]*height:\s*44px !important[^}]*min-width:\s*44px[^}]*min-height:\s*44px/s,
    );
  });

  it('allocates the full function-key strip to adjacent semantic button cells', () => {
    const bar = themeBlock(/\.fm-function-key-bar\s*\{([^}]*justify-content:[^}]*)\}/);
    const list = themeBlock(/\.fm-function-key-list\s*\{([^}]*)\}/);
    const key = themeBlock(/\.fm-function-key\s*\{([^}]*)\}/);
    expect(bar).toContain('gap: 0');
    expect(list).toContain('display: flex');
    expect(list).toContain('width: 100%');
    expect(list).toContain('gap: 0');
    expect(key).toContain('flex: 1 1 0');
    expect(key).toContain('min-height: 28px');
    expect(themeCss).toMatch(/\.fm-function-key:focus-visible\s*\{[^}]*outline:/s);
    expect(themeCss).toMatch(
      /@media \(max-width: 720px\)\s*\{[\s\S]*?\.fm-function-key-list\s*\{[^}]*grid-template-columns:\s*repeat\(4, minmax\(0, 1fr\)\)/s,
    );
  });

  it('gives activity rows the full popover width rather than toolbar-button sizing', () => {
    const item = themeBlock(/\.fm-activity-popover > button\.fm-activity-item\s*\{([^}]*)\}/);
    expect(item).toContain('display: grid');
    expect(item).toContain('grid-template-columns: minmax(0, 1fr)');
    expect(item).toContain('box-sizing: border-box');
    expect(item).toContain('width: 100%');
    expect(themeCss).toMatch(/\.fm-activity-target\s*\{[^}]*white-space:\s*nowrap/s);
  });

  it('aligns the Knowledge folder filter within the pane header frame', () => {
    const filter = themeBlock(/\.fm-knowledge-folder-filter\s*\{([^}]*)\}/);
    const intent = themeBlock(
      /\.fm-app-shell \.fm-knowledge-search-toolbar > select\.fm-knowledge-intent\.browser-default\s*\{([^}]*)\}/,
    );
    expect(filter).toContain('height: var(--fm-row-height)');
    expect(filter).toContain('background: var(--fm-surface-elevated)');
    expect(filter).toContain('margin: 0');
    expect(filter).toContain('color: var(--fm-text-muted)');
    expect(filter).toContain('font-size: 0.92em');
    expect(filter).toContain('font-weight: 600');
    expect(themeCss).toMatch(
      /\.fm-knowledge-folder-filter > span\s*\{[^}]*top:\s*2px[^}]*text-overflow:\s*ellipsis[^}]*font-size:\s*0\.92em/s,
    );
    expect(themeCss).toMatch(
      /\.fm-knowledge-folder-filter\s+>\s+input\[type="checkbox"\]\s+\+\s+span:not\(\.lever\)::before,[\s\S]*?::after\s*\{[^}]*top:\s*-1px/s,
    );
    expect(intent).toContain('background: transparent');
    expect(intent).toContain('border: 0');
    expect(intent).toContain('min-height: 0');
    expect(intent).toContain('color: var(--fm-text-muted)');
    expect(intent).toContain('font-size: 0.92em');
    expect(intent).toContain('font-weight: 600');
    expect(themeCss).toMatch(
      /select\.fm-knowledge-intent\.browser-default:focus-visible\s*\{[^}]*outline:/s,
    );
  });

  it('gives conflict resolution more width without overflowing narrow viewports', () => {
    expect(themeCss).toMatch(
      /\.modal\.fm-conflict-dialog\s*\{[^}]*width:\s*min\(44rem, calc\(100vw - 2rem\)\) !important[^}]*max-width:\s*min\(44rem, calc\(100vw - 2rem\)\) !important[^}]*max-height:\s*calc\(100vh - 2rem\) !important/s,
    );
  });

  it('does not highlight directory rows on mouse hover', () => {
    expect(directoryTableCss).not.toMatch(/\.fm-directory-row:hover/);
  });

  it('keeps the arrow cursor over directory rows', () => {
    expect(directoryTableCss).toMatch(/\.fm-directory-row\s*[,{][^}]*cursor:\s*default/s);
    expect(directoryTableCss).toMatch(
      /\.fm-pointer-file-dragging\[data-file-drag-effect="move"\][^}]*cursor:\s*default\s*!important/s,
    );
    expect(directoryTableCss).toMatch(
      /\.fm-pointer-file-dragging\[data-file-drag-effect="copy"\][^}]*cursor:\s*default\s*!important/s,
    );
    expect(directoryTableCss).toMatch(
      /\.fm-pointer-file-dragging\[data-file-drag-effect="none"\][^}]*cursor:\s*not-allowed\s*!important/s,
    );
    expect(directoryTableCss).not.toMatch(/cursor:\s*(?:move|copy)\s*!important/);
  });

  it('centres pointer-drag operation signs with CSS geometry', () => {
    expect(directoryTableCss).toMatch(
      /\.fm-file-drag-effect::before,\s*\.fm-file-drag-effect-copy::after\s*\{[^}]*position:\s*absolute[^}]*top:\s*50%[^}]*left:\s*50%[^}]*transform:\s*translate\(-50%, -50%\)/s,
    );
    expect(directoryTableCss).toMatch(
      /\.fm-file-drag-effect::before\s*\{[^}]*width:\s*0\.55rem[^}]*height:\s*2px/s,
    );
    expect(directoryTableCss).toMatch(
      /\.fm-file-drag-effect-copy::after\s*\{[^}]*width:\s*2px[^}]*height:\s*0\.55rem/s,
    );
  });

  it('keeps populated Materialized labels close to their settings controls', () => {
    expect(materializedCss).toMatch(
      /\.fm-app-shell \.input-field > label:not\(\.label-icon\)\.active\s*\{[^}]*transform:\s*none/s,
    );
  });

  it('uses a font-independent command-palette loupe and legible shortcut chips', () => {
    expect(materializedCss).toMatch(
      /\.fm-command-palette \.mm-command-palette-search-icon\s*\{[^}]*font-size:\s*0/s,
    );
    expect(materializedCss).toMatch(
      /\.fm-command-palette \.mm-command-palette-search-icon::before/s,
    );
    expect(materializedCss).toMatch(
      /\.fm-command-palette \.mm-command-palette-command kbd\s*\{[^}]*background:\s*var\(--fm-selection-inactive\)[^}]*color:\s*var\(--fm-text\)/s,
    );
  });

  it('keeps directory and viewer content inside its pane grid track', () => {
    expect(paneCss).toMatch(/\.fm-pane\s*\{[^}]*grid-template-columns:\s*minmax\(0,\s*1fr\)/s);
    expect(fileViewerCss).toMatch(/\.fm-file-viewer\s*\{[^}]*min-width:\s*0/s);
    expect(fileViewerCss).toMatch(
      /\.fm-file-viewer-loading\s*\{[^}]*display:\s*grid[^}]*place-items:\s*center/s,
    );
    expect(fileViewerCss).toMatch(
      /\.fm-file-viewer-loading-spinner\s*\{[^}]*animation:\s*fm-file-viewer-loading-spin [^;}]+ infinite/s,
    );
    expect(fileViewerCss).toMatch(/@keyframes fm-file-viewer-loading-spin/);
    expect(fileViewerCss).toMatch(
      /@media \(prefers-reduced-motion: reduce\)\s*\{[^}]*\.fm-file-viewer-loading-spinner\s*\{[^}]*animation:\s*none/s,
    );
  });

  it('keeps knowledge results below the tab strip without horizontal overflow', () => {
    expect(paneCss).toMatch(
      /\.fm-pane-viewer > \.fm-pane-tabs\s*\{[^}]*flex:\s*0 0 var\(--fm-header-height\)/s,
    );
    expect(themeCss).toMatch(/\.fm-knowledge-search\s*\{[^}]*overflow:\s*hidden/s);
    expect(themeCss).toMatch(/\.fm-knowledge-results-body\s*\{[^}]*overflow-y:\s*auto/s);
    expect(themeCss).toMatch(
      /\.fm-knowledge-results-section\s*\{[^}]*padding:\s*0\.75rem 0 0 1rem/s,
    );
    expect(themeCss).toMatch(/\.fm-knowledge-results-body\s*\{[^}]*padding-inline-end:\s*1rem/s);
    expect(themeCss).not.toMatch(
      /\.fm-knowledge-search-toolbar > textarea#fm-knowledge-subjects:focus-visible/,
    );
    expect(themeCss).toMatch(
      /\.fm-knowledge-search-toolbar > textarea#fm-knowledge-subjects\s*\{[^}]*outline:\s*0/s,
    );
    expect(themeCss).toMatch(
      /\.fm-app-shell \.fm-knowledge-search-submit\.btn-icon,\s*\.fm-app-shell \.fm-knowledge-settings-trigger\.btn-icon\s*\{[^}]*width:\s*var\(--fm-row-height\)[^}]*height:\s*var\(--fm-row-height\)[^}]*padding:\s*0/s,
    );
    expect(themeCss).toMatch(
      /\.fm-app-shell \.fm-knowledge-search-toolbar > select\.fm-knowledge-intent\.browser-default\s*\{[^}]*height:\s*calc\(var\(--fm-row-height\) - 4px\)/s,
    );
    expect(themeCss).not.toMatch(/\.fm-knowledge-search-options\s*\{/);
    expect(themeCss).toMatch(
      /:where\(\.fm-knowledge-source-link span\)\s*\{[^}]*text-overflow:\s*ellipsis[^}]*white-space:\s*nowrap/s,
    );
    expect(themeCss).toMatch(/\.fm-knowledge-needs\s*\{[^}]*border:\s*0/s);
    expect(themeCss).toMatch(/:where\(\.fm-knowledge-needs label > span\)\s*\{[^}]*border:\s*0/s);
    expect(themeCss).toMatch(/\.fm-knowledge-document-list\s*\{[^}]*list-style:\s*none/s);
    expect(themeCss).toMatch(
      /\.fm-knowledge-document-heading\s*\{[^}]*grid-template-columns:\s*1\.5rem minmax\(0,\s*1fr\)/s,
    );
    expect(themeCss).toMatch(
      /@media \(prefers-reduced-motion: reduce\)\s*\{[^}]*\.fm-knowledge-search-spinner\s*\{[^}]*animation:\s*none/s,
    );
    expect(themeCss).toMatch(
      /\.fm-knowledge-ask-bar\s*\{[^}]*min-height:\s*var\(--fm-row-height\)/s,
    );
    expect(themeCss).toMatch(/\.fm-knowledge-results-section\s*\{[^}]*flex:\s*1 1 0/s);
    expect(themeCss).toMatch(/\.fm-knowledge-answer\s*\{[^}]*flex:\s*0 0 auto/s);
  });

  it('lets semantic enrolment consent wrap without covering its action', () => {
    expect(materializedCss).toMatch(
      /\.fm-semantic-library-confirmation\s+input\[type="checkbox"\]\s+\+ span:not\(\.lever\)\s*\{[^}]*height:\s*auto[^}]*min-height:\s*20px/s,
    );
  });

  it('uses Marta-like inactive tabs while preserving the selected-tab surface', () => {
    const darkTheme = THEMES.dark.colours;
    const tabRule = paneCss.match(/\.fm-pane-tab\s*\{([^}]*)\}/s)?.[1];
    const selectedTabRule = paneCss.match(
      /\.fm-pane-tab\[aria-selected="true"\]\s*\{([^}]*)\}/s,
    )?.[1];

    expect(darkTheme['--fm-tab-inactive-background']).toBe('#1d2026');
    expect(tabRule).toContain('background: var(--fm-tab-inactive-background)');
    expect(selectedTabRule).toContain('background: var(--fm-surface-elevated)');
  });

  it('keeps the favourites menu width stable when row actions appear', () => {
    const menuRule = paneCss.match(/\.fm-favourites-menu\s*\{([^}]*)\}/s)?.[1];

    expect(menuRule).toContain('width: min(18rem, calc(100vw - 0.5rem))');
    expect(menuRule).not.toMatch(/\bmin-width:/);
    expect(menuRule).not.toMatch(/\bmax-width:/);
  });

  it('keeps the add-favourite controls compact', () => {
    expect(paneCss).toMatch(
      /\.fm-app-shell\s+\.fm-favourites-add\s*>\s*input\[type="text"\]:not\(\.browser-default\)\s*\{[^}]*height:\s*var\(--fm-row-height\)/s,
    );
    expect(paneCss).toMatch(
      /\.fm-app-shell\s+\.fm-favourites-add-button\.btn-icon\s*\{[^}]*width:\s*var\(--fm-row-height\)[^}]*height:\s*var\(--fm-row-height\)/s,
    );
  });

  it('allows a longer favourites list before scrolling', () => {
    const menuRule = paneCss.match(/\.fm-favourites-menu\s*\{([^}]*)\}/s)?.[1];

    expect(menuRule).toContain(
      'max-height: min(32rem, calc(100vh - var(--fm-row-height) * 2 - 0.75rem))',
    );
  });

  it('aligns server and OneDrive connection statuses at the right edge', () => {
    const connectionRowRule = paneCss.match(
      /\.fm-favourites-recents > button\.fm-server-item,\s*\.fm-favourites-recents > button\.fm-cloud-item\s*\{([^}]*)\}/s,
    )?.[1];

    expect(connectionRowRule).toContain('display: flex');
    expect(connectionRowRule).toContain('justify-content: space-between');
  });

  it('keeps Markdown body and headings on the compact application scale', () => {
    expect(fileViewerCss).toMatch(
      /\.fm-file-viewer-markdown\s*\{[^}]*font-size:\s*var\(--fm-font-size\)/s,
    );
    expect(fileViewerCss).toMatch(/\.fm-file-viewer-markdown h1\s*\{\s*font-size:\s*1\.5em;/);
    expect(fileViewerCss).toMatch(/\.fm-file-viewer-markdown h6\s*\{\s*font-size:\s*0\.92em;/);
    expect(fileViewerCss).toMatch(/\.fm-file-viewer-markdown code\s*\{[^}]*font-size:\s*0\.92em/s);
    expect(fileViewerCss).toMatch(
      /\.fm-file-viewer-markdown sub,[^}]*\{[^}]*vertical-align:\s*baseline/s,
    );
    expect(fileViewerCss).toMatch(
      /\.fm-file-viewer-markdown ul[^}]*\{[^}]*list-style-type:\s*disc !important/s,
    );
  });
});
