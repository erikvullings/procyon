import type { LanConflictPolicy, LanStatus, Location, Operation } from '../../models';

/** Transfer between computers on the local network (task 0453). Only the desktop host listens. */
export interface LanClient {
  lanStatus(): Promise<LanStatus>;
  configureLan(enabled: boolean, deviceName: string): Promise<void>;
  /** A code for the other computer to type; good for one attempt. */
  openLanPairing(): Promise<string>;
  closeLanPairing(): Promise<void>;
  pairLanDevice(device: string, code: string): Promise<void>;
  updateLanPeer(device: string, name: string, autoAcceptFolder?: Location): Promise<void>;
  removeLanPeer(device: string): Promise<void>;
  sendToLanDevice(device: string, sources: readonly Location[]): Promise<Operation>;
  acceptLanOffer(offer: string, folder: Location, policy: LanConflictPolicy): Promise<Operation>;
  declineLanOffer(offer: string): Promise<void>;
}
