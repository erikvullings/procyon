/**
 * List editing for the chat composer. The draft shows a bullet as a "• " glyph, so a list reads as
 * a list while it is typed; it becomes markdown's "- " when the message is sent, and back again when
 * a message is put in the draft to edit. Ordered items keep their "1. " markers, which are markdown
 * already. Each function works on the line the caret is on and returns the new text and caret.
 */

export const BULLET = '• ';

export interface DraftEdit {
  readonly text: string;
  readonly caret: number;
}

const lineStart = (text: string, caret: number): number => text.lastIndexOf('\n', caret - 1) + 1;

const lineEnd = (text: string, caret: number): number => {
  const end = text.indexOf('\n', caret);
  return end === -1 ? text.length : end;
};

/** Typing "- " or "* " at the start of a line turns it into a bullet. */
export function convertTypedBullet(text: string, caret: number): DraftEdit | undefined {
  const start = lineStart(text, caret);
  const line = text.slice(start, lineEnd(text, caret));
  const match = /^(\s*)[-*] /.exec(line);
  if (match === null || caret < start + match[0].length) return undefined;
  const replacement = `${match[1]}${BULLET}`;
  const next = text.slice(0, start) + replacement + text.slice(start + match[0].length);
  return { text: next, caret: caret + replacement.length - match[0].length };
}

/**
 * Enter on a list item starts the next item with the same marker (the next number for an ordered
 * list). Enter on an empty item ends the list. Returns `undefined` when the line is no list item.
 */
export function continueList(text: string, caret: number): DraftEdit | undefined {
  const start = lineStart(text, caret);
  const end = lineEnd(text, caret);
  const match = /^(\s*)(•|(\d+)\.) (.*)$/.exec(text.slice(start, end));
  if (match === null) return undefined;
  const [marker, indent = '', , ordered, body = ''] = match;
  if (caret < start + indent.length + (marker.length - body.length)) return undefined;
  if (body.trim() === '') {
    return { text: text.slice(0, start) + text.slice(end), caret: start };
  }
  const next = ordered === undefined ? BULLET : `${Number(ordered) + 1}. `;
  const insert = `\n${indent}${next}`;
  return { text: text.slice(0, caret) + insert + text.slice(caret), caret: caret + insert.length };
}

/** The draft as markdown: each "• " bullet becomes "- ". */
export function draftToMarkdown(draft: string): string {
  return draft.replace(/^(\s*)• /gm, '$1- ');
}

/** A message as a draft: each markdown "- " or "* " bullet shows as "• ". */
export function markdownToDraft(markdown: string): string {
  return markdown.replace(/^(\s*)[-*] /gm, `$1${BULLET}`);
}
