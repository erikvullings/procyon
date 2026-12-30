/** What to mark in a passage: the closest sentence, and the label it was closest to. */
export interface PassageHighlight {
  readonly sentence?: string;
  readonly term?: string;
}

/** Whole words only, whatever whitespace separates them. */
function pattern(text: string): RegExp | undefined {
  const words = text.trim().split(/\s+/u).filter(Boolean);
  if (words.length === 0) return undefined;
  const escaped = words.map((word) => word.replace(/[.*+?^${}()|[\]\\]/gu, '\\$&'));
  return new RegExp(`(?<![\\p{L}\\p{N}])${escaped.join('\\s+')}(?![\\p{L}\\p{N}])`, 'giu');
}

/** Wraps every match, also one that runs across emphasis or links. */
function mark(root: DocumentFragment, expression: RegExp, className: string): void {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const nodes: Text[] = [];
  while (walker.nextNode()) nodes.push(walker.currentNode as Text);
  const ranges = [
    ...nodes
      .map((node) => node.data)
      .join('')
      .matchAll(expression),
  ].map((match) => [match.index, match.index + match[0].length] as const);
  let offset = 0;
  for (const node of nodes) {
    const text = node.data;
    const parts: (string | Node)[] = [];
    let end = 0;
    for (const [from, to] of ranges) {
      const start = Math.max(from - offset, 0);
      const stop = Math.min(to - offset, text.length);
      if (start >= stop) continue;
      const element = document.createElement('mark');
      element.className = className;
      element.textContent = text.slice(start, stop);
      parts.push(text.slice(end, start), element);
      end = stop;
    }
    if (parts.length > 0) node.replaceWith(...parts, text.slice(end));
    offset += text.length;
  }
}

/** The words of rendered HTML. */
export function plainText(html: string): string {
  const template = document.createElement('template');
  template.innerHTML = html;
  return template.content.textContent ?? '';
}

/**
 * Marks the sentence and term in already sanitised HTML. Only text is wrapped, so nothing in the
 * passage can become markup.
 */
export function highlightHtml(html: string, highlight: PassageHighlight): string {
  const template = document.createElement('template');
  template.innerHTML = html;
  const sentence = pattern(highlight.sentence ?? '');
  if (sentence !== undefined) mark(template.content, sentence, 'fm-best-sentence');
  const term = pattern(highlight.term ?? '');
  if (term !== undefined) mark(template.content, term, 'fm-term-hit');
  return template.innerHTML;
}
