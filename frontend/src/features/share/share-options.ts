import type { Location } from '../../models';
import { canShare } from '../share-link/share-link-actions';

/** The one "Share" action (task 0539). */
export const SHARE_ACTION_ID = 'client.share';

/** A way of sharing. */
export type ShareOption = 'qr' | 'system' | 'providerLink' | 'serverLink';

/**
 * The ways of sharing that apply to `locations`. With nothing chosen, those that still have
 * something to show: running shares, and receiving files.
 */
export function shareOptions(
  runtime: string,
  platform: string | undefined,
  locations: readonly Location[],
): ShareOption[] {
  const local = locations.every((location) => location.providerId === 'local');
  const desktop = runtime !== 'http';
  const options: ShareOption[] = [];
  if (local && desktop) options.push('qr');
  if (
    local &&
    desktop &&
    locations.length > 0 &&
    (platform === 'macos' || platform === 'windows')
  ) {
    options.push('system');
  }
  const [only] = locations;
  if (locations.length === 1 && only !== undefined && canShare(only)) options.push('providerLink');
  if (local && !desktop) options.push('serverLink');
  // Running shares are listed and stopped from these, so they stay reachable from anywhere.
  if (!local) options.push(desktop ? 'qr' : 'serverLink');
  return options;
}
