import { issueMediaToken } from './generated/file-manager-api';
import { getSessionToken } from './session-token';

/**
 * Short-lived, path-scoped tokens for URLs a media element or the map library fetches directly
 * (task 0521): those requests cannot send an `Authorization` header, and the device token must
 * never travel in a URL. Cached until a minute before the server's expiry.
 */
const REFRESH_MARGIN_MS = 60_000;

interface CachedToken {
  readonly token: string;
  readonly refreshAt: number;
}

const cache = new Map<string, CachedToken>();

/**
 * Returns a token for `?token=` on URLs under `pathPrefix`, or `undefined` when the server
 * needs none (no device token is held, as in development mode). `resource` is the exact
 * `location`/`locations` value of a file URL: its token opens that file only.
 */
export async function mediaTokenFor(
  pathPrefix: string,
  resource?: string,
): Promise<string | undefined> {
  if (getSessionToken() === undefined) return undefined;
  const key = JSON.stringify([pathPrefix, resource]);
  const cached = cache.get(key);
  if (cached !== undefined && Date.now() < cached.refreshAt) return cached.token;
  const response = await issueMediaToken(
    resource === undefined ? { path: pathPrefix } : { path: pathPrefix, resource },
  );
  if (response.status !== 200) return undefined;
  for (const [other, entry] of cache) if (Date.now() >= entry.refreshAt) cache.delete(other);
  cache.set(key, {
    token: response.data.token,
    refreshAt: Date.now() + response.data.expiresInSeconds * 1000 - REFRESH_MARGIN_MS,
  });
  return response.data.token;
}

/** Forgets cached tokens, e.g. after the device token changed. */
export function resetMediaTokensForTests(): void {
  cache.clear();
}
