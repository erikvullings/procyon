/** A web page on the local network that downloads the shared files (task 0539); desktop only. */
export interface LanShare {
  id: string;
  url: string;
  /** The address as a QR code. */
  qrSvg: string;
  names: string[];
  /** Unix time in milliseconds. */
  expiresAt: number;
}
