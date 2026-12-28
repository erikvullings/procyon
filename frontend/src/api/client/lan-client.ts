import type {
  LanConflictPolicy,
  LanReceive,
  LanShare,
  LanStatus,
  Location,
  Operation,
  SharedLink,
} from '../../models';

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
  /** Shares files on a web page any device on the network can open (task 0539). */
  startLanShare(
    sources: readonly Location[],
    minutes: number,
    receive?: LanReceive,
  ): Promise<LanShare>;
  listLanShares(): Promise<LanShare[]>;
  stopLanShare(id: string): Promise<void>;
  /** A read-only link to files of a server; only the browser app has a server. */
  createSharedLink(sources: readonly Location[], minutes: number): Promise<SharedLink>;
  listSharedLinks(): Promise<SharedLink[]>;
  revokeSharedLink(id: string): Promise<void>;
  /** Opens the system's share sheet (AirDrop, Mail, ...); desktop on macOS and Windows. */
  shareWithSystem(sources: readonly Location[]): Promise<void>;
}
