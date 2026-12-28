/** Sending files between computers on the local network (task 0453); desktop only. */
import type { Location } from './location';

export interface LanPeer {
  id: string;
  name: string;
  online: boolean;
  /** Where its offers go without asking. */
  autoAcceptFolder?: Location | null;
}

export interface LanDevice {
  id: string;
  name: string;
}

export interface LanOffer {
  id: string;
  name: string;
  /** The offered files and folders. */
  items: string[];
  files: number;
  bytes: number;
}

export interface LanStatus {
  enabled: boolean;
  deviceName: string;
  peers: LanPeer[];
  devices: LanDevice[];
  offers: LanOffer[];
}

export type LanConflictPolicy = 'keepBoth' | 'replace' | 'skip';
