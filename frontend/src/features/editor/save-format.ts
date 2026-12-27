/** What `.editorconfig` changes in the text when it is saved (task 0512). */
import type { EditorConfig } from '../../models';

function trimLine(line: string): string {
  let end = line.length;
  while (end > 0 && (line[end - 1] === ' ' || line[end - 1] === '\t')) end -= 1;
  return end === line.length ? line : line.slice(0, end);
}

/**
 * The text to write. `insert_final_newline = false` leaves an existing final newline alone: saving
 * never removes content the person did not ask to have removed.
 */
export function prepareForSave(content: string, config: EditorConfig | undefined): string {
  let text = content;
  // A loop, not `/[ \t]+$/gm`: that backtracks quadratically over long runs inside a line.
  if (config?.trimTrailingWhitespace === true) text = text.split('\n').map(trimLine).join('\n');
  if (config?.insertFinalNewline === true && text !== '' && !text.endsWith('\n')) text += '\n';
  return text;
}
