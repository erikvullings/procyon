import type { Location } from './index';
import type { LanConflictPolicy } from './lan';

/** A running share: a web page others download the shared files from (task 0539). */
export interface SharedLink {
  id: string;
  url: string;
  names: string[];
  /** Unix time in milliseconds. */
  expiresAt: number;
}

/** A page on the local network served by this computer; desktop only. */
export interface LanShare extends SharedLink {
  /** The address as a QR code. */
  qrSvg: string;
  /** The folder files sent back go to, when the page takes them. */
  receiveFolder?: string | null;
}

/** Where files sent back through the page go, and what happens when a name is taken. */
export interface LanReceive {
  folder: Location;
  /** Nobody on the network may replace a file, so there is no such choice. */
  policy: Exclude<LanConflictPolicy, 'replace'>;
}
