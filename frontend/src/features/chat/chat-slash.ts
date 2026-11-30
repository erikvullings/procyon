/**
 * A message that starts with a skill's name (`/release tidy up`) asks with that skill (task 0377).
 * The "/" and "@" menu itself is shared with the terminal: see `composer/composer-menu.ts`.
 */

/**
 * A message that starts with a skill's name asks with that skill; the name is taken off the text.
 * Anything else is sent as typed.
 */
export function parseSkillInvocation(
  draft: string,
  skillNames: readonly string[],
): { readonly skill?: string; readonly text: string } {
  const match = /^\/(\S+)(?:\s+|$)/.exec(draft);
  if (match === null || !skillNames.includes(match[1] ?? '')) return { text: draft };
  return { skill: match[1] ?? '', text: draft.slice(match[0].length) };
}
