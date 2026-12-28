/** The selected entries or, with nothing selected, the one under the cursor. */
export function actedOn<T extends { readonly id: string }>(
  chosen: readonly T[],
  shown: readonly T[],
  cursor: string | undefined,
): readonly T[] {
  return chosen.length > 0 ? chosen : shown.filter((entry) => entry.id === cursor);
}
