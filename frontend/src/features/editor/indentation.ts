/** How a file is indented (task 0512): read from its text, overridden by `.editorconfig`. */
import type { EditorConfig } from '../../models';

export interface Indentation {
  readonly useTabs: boolean;
  /** Columns one indentation level adds. */
  readonly width: number;
  /** Columns a tab character is drawn as. */
  readonly tabWidth: number;
}

export interface DetectedIndentation {
  readonly useTabs: boolean;
  /** Unknown for tabs, and for spaces that show no step of 2, 4 or 8. */
  readonly width?: number;
}

const SCANNED_LINES = 1000;
const WIDTHS = [2, 4, 8] as const;
const DEFAULT_WIDTH = 2;
const DEFAULT_TAB_WIDTH = 4;

/** Tabs or spaces, and the width of a level, by majority over the first lines. */
export function detectIndentation(content: string): DetectedIndentation | undefined {
  let tabLines = 0;
  let spaceLines = 0;
  let previous = 0;
  const steps = new Map<number, number>();
  let start = 0;
  for (let line = 0; line < SCANNED_LINES && start < content.length; line += 1) {
    const newline = content.indexOf('\n', start);
    const end = newline === -1 ? content.length : newline;
    let spaces = 0;
    while (content[start + spaces] === ' ') spaces += 1;
    const blank = start + spaces === end;
    if (content[start] === '\t') {
      tabLines += 1;
    } else if (!blank) {
      if (spaces >= 2) spaceLines += 1;
      const step = Math.abs(spaces - previous);
      if (WIDTHS.some((width) => width === step)) steps.set(step, (steps.get(step) ?? 0) + 1);
      previous = spaces;
    }
    start = end + 1;
  }
  if (tabLines === 0 && spaceLines === 0) return undefined;
  if (tabLines > spaceLines) return { useTabs: true };
  let width: number | undefined;
  for (const candidate of WIDTHS) {
    if ((steps.get(candidate) ?? 0) > (width === undefined ? 0 : (steps.get(width) ?? 0))) {
      width = candidate;
    }
  }
  return { useTabs: false, ...(width === undefined ? {} : { width }) };
}

export function resolveIndentation(content: string, config?: EditorConfig): Indentation {
  const detected = detectIndentation(content);
  const useTabs =
    config?.indentStyle === undefined || config.indentStyle === null
      ? (detected?.useTabs ?? false)
      : config.indentStyle === 'tab';
  const tabWidth = config?.tabWidth ?? config?.indentSize ?? DEFAULT_TAB_WIDTH;
  const width = config?.indentSize ?? (useTabs ? tabWidth : (detected?.width ?? DEFAULT_WIDTH));
  return { useTabs, width, tabWidth };
}
