import type { SharedLink } from '../../models';
import { resolveBaseUrl } from '../fetch-mutator';
import type { SharedLinkDto } from '../generated/models';

/** The server answers with the page's path; the link others open carries its address too. */
export function toSharedLink(link: SharedLinkDto): SharedLink {
  return {
    id: link.id,
    url: new URL(`${resolveBaseUrl()}${link.path}`, window.location.href).href,
    names: link.names,
    expiresAt: Date.parse(link.expiresAt),
  };
}
