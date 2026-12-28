import type { LanOffer } from '../../models';

export const LAN_TRANSFER_ACTION_ID = 'client.lanTransfer';

/** How often incoming offers are looked for. */
export const LAN_OFFER_POLL_MS = 3000;

/** The offers not reported before; remembers them in `seen`. */
export function newOffers(seen: Set<string>, offers: readonly LanOffer[]): LanOffer[] {
  const fresh = offers.filter((offer) => !seen.has(offer.id));
  for (const offer of fresh) seen.add(offer.id);
  return fresh;
}
