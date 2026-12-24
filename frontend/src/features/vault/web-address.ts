/**
 * The page a stored address opens, or nothing when it is not a web page. A bare host gets
 * `https://`; other schemes and addresses carrying credentials are never opened.
 */
export function webPageOf(address: string): string | undefined {
  const text = address.trim();
  if (text === '' || /\s/.test(text)) return undefined;
  try {
    const url = new URL(text.includes('://') ? text : `https://${text}`);
    const web = url.protocol === 'http:' || url.protocol === 'https:';
    return web && url.username === '' && url.password === '' ? url.href : undefined;
  } catch {
    return undefined;
  }
}
