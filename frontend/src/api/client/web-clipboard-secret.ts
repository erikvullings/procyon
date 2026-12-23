/**
 * The browser clipboard for vault secrets. It stays free of the i18n catalogue, which the client
 * adapters must not pull in.
 */
export async function copyWebClipboard(value: string): Promise<void> {
  await navigator.clipboard.writeText(value);
}

/**
 * Empties the browser clipboard if it still holds `value`. A browser may forbid reading it; then
 * it is emptied anyway, since leaving a password behind is the worse outcome.
 */
export async function clearWebClipboard(value: string): Promise<void> {
  const current = await navigator.clipboard?.readText?.().catch(() => undefined);
  if (current === undefined || current === value) await copyWebClipboard('');
}
