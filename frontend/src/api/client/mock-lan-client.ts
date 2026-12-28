import type {
  LanConflictPolicy,
  LanReceive,
  LanShare,
  LanStatus,
  Location,
  Operation,
  SharedLink,
} from '../../models';
import type { LanClient } from './lan-client';

/** A paired computer, a nearby one and an offer, enough to try the dialog. */
export class MockLanClient implements LanClient {
  private status: LanStatus = {
    enabled: false,
    deviceName: 'This computer',
    peers: [{ id: 'peer-1', name: 'Windows PC', online: true }],
    devices: [{ id: 'device-1', name: 'Laptop' }],
    offers: [{ id: 'offer-1', name: 'Windows PC', items: ['report.pdf'], files: 1, bytes: 48_000 }],
  };

  lanStatus(): Promise<LanStatus> {
    const { enabled, devices, offers } = this.status;
    return Promise.resolve(
      enabled ? { ...this.status, devices, offers } : { ...this.status, devices: [], offers: [] },
    );
  }

  configureLan(enabled: boolean, deviceName: string): Promise<void> {
    this.status = { ...this.status, enabled, deviceName };
    return Promise.resolve();
  }

  openLanPairing(): Promise<string> {
    return Promise.resolve('123456');
  }

  closeLanPairing(): Promise<void> {
    return Promise.resolve();
  }

  pairLanDevice(device: string, _code: string): Promise<void> {
    const found = this.status.devices.find((candidate) => candidate.id === device);
    if (found === undefined) return Promise.reject(new Error('the device is not on the network'));
    this.status = {
      ...this.status,
      devices: this.status.devices.filter((candidate) => candidate.id !== device),
      peers: [...this.status.peers, { ...found, online: true }],
    };
    return Promise.resolve();
  }

  updateLanPeer(device: string, name: string, autoAcceptFolder?: Location): Promise<void> {
    this.status = {
      ...this.status,
      peers: this.status.peers.map((peer) =>
        peer.id === device ? { ...peer, name, autoAcceptFolder: autoAcceptFolder ?? null } : peer,
      ),
    };
    return Promise.resolve();
  }

  removeLanPeer(device: string): Promise<void> {
    this.status = { ...this.status, peers: this.status.peers.filter((peer) => peer.id !== device) };
    return Promise.resolve();
  }

  sendToLanDevice(_device: string, _sources: readonly Location[]): Promise<Operation> {
    return Promise.reject(new Error('nothing is sent in the preview'));
  }

  acceptLanOffer(
    _offer: string,
    _folder: Location,
    _policy: LanConflictPolicy,
  ): Promise<Operation> {
    return Promise.reject(new Error('nothing is received in the preview'));
  }

  declineLanOffer(offer: string): Promise<void> {
    this.status = {
      ...this.status,
      offers: this.status.offers.filter((waiting) => waiting.id !== offer),
    };
    return Promise.resolve();
  }

  private shares: LanShare[] = [];

  private links: SharedLink[] = [];

  createSharedLink(sources: readonly Location[], minutes: number): Promise<SharedLink> {
    const link: SharedLink = {
      id: `link-${this.links.length + 1}`,
      url: 'https://files.example.test/api/v1/shared/0123456789abcdef0123456789abcdef/',
      names: sources.map((source) => decodeURIComponent(source.uri.split('/').pop() ?? '')),
      expiresAt: Date.now() + minutes * 60_000,
    };
    this.links = [...this.links, link];
    return Promise.resolve(link);
  }

  listSharedLinks(): Promise<SharedLink[]> {
    return Promise.resolve(this.links.filter((link) => link.expiresAt > Date.now()));
  }

  revokeSharedLink(id: string): Promise<void> {
    this.links = this.links.filter((link) => link.id !== id);
    return Promise.resolve();
  }

  shareWithSystem(_sources: readonly Location[]): Promise<void> {
    return Promise.resolve();
  }

  startLanShare(
    sources: readonly Location[],
    minutes: number,
    _receive?: LanReceive,
  ): Promise<LanShare> {
    const share: LanShare = {
      id: `share-${this.shares.length + 1}`,
      url: 'http://192.168.1.20:52100/s/0123456789abcdef0123456789abcdef/',
      qrSvg:
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"><rect width="1" height="1"/></svg>',
      names: sources.map((source) => decodeURIComponent(source.uri.split('/').pop() ?? '')),
      expiresAt: Date.now() + minutes * 60_000,
    };
    this.shares = [...this.shares, share];
    return Promise.resolve(share);
  }

  listLanShares(): Promise<LanShare[]> {
    return Promise.resolve(this.shares.filter((share) => share.expiresAt > Date.now()));
  }

  stopLanShare(id: string): Promise<void> {
    this.shares = this.shares.filter((share) => share.id !== id);
    return Promise.resolve();
  }
}
