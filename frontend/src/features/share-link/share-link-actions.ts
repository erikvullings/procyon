import type { Location } from '../../models';

/** Creates a link that others can open the selected file or folder through (task 0507). */
export const SHARE_LINK_ACTION_ID = 'client.shareLink';

/** What the dialog shares. */
export interface ShareLinkDialogRequest {
  readonly location: Location;
  readonly name: string;
}

/** Providers that can create share links; the dialog is not offered for the others. */
const SHARING_PROVIDERS: ReadonlySet<string> = new Set(['onedrive', 's3']);

/** Whether the provider of `location` can create share links. */
export function canShare(location: Location): boolean {
  return SHARING_PROVIDERS.has(location.providerId);
}

/**
 * How long a presigned S3 download can last, in hours. Such a link is always for anyone who has
 * it, only reads, cannot be taken back and lasts at most seven days.
 */
export const PRESIGNED_HOURS = [1, 24, 168] as const;

/** Whether links for `location` are presigned downloads, with their fixed choices. */
export function isPresigned(location: Location): boolean {
  return location.providerId === 's3';
}

/**
 * The end of the chosen expiry day as an ISO instant, or `undefined` for no expiry. The day is a
 * local calendar date (`yyyy-mm-dd`), so the link works through the whole of it.
 */
export function expiryInstant(day: string): string | undefined {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(day);
  if (match === null) return undefined;
  const [, year, month, date] = match;
  const end = new Date(Number(year), Number(month) - 1, Number(date), 23, 59, 59);
  return Number.isNaN(end.getTime()) ? undefined : end.toISOString();
}
