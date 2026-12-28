import { describe, expect, it } from 'vitest';

import type { Location } from '../../models';
import { shareOptions } from './share-options';

const local: Location = { providerId: 'local', uri: 'file:///tmp/a.txt' };
const s3: Location = { providerId: 's3', uri: 's3://c/a.txt' };

describe('shareOptions', () => {
  it('offers the QR page and the system sheet for local files on a desktop', () => {
    expect(shareOptions('tauri', 'macos', [local])).toEqual(['qr', 'system']);
    expect(shareOptions('tauri', 'linux', [local])).toEqual(['qr']);
  });

  it('offers a provider link for one file of a provider that makes links', () => {
    expect(shareOptions('tauri', 'macos', [s3])).toEqual(['providerLink', 'qr']);
    expect(shareOptions('http', 'linux', [s3, s3])).toEqual(['serverLink']);
  });

  it('keeps running shares reachable from another kind of location', () => {
    expect(shareOptions('tauri', 'linux', [{ providerId: 'sftp', uri: 'sftp://c/a' }])).toEqual([
      'qr',
    ]);
  });

  it('offers a server link for server files in the browser', () => {
    expect(shareOptions('http', 'macos', [local, local])).toEqual(['serverLink']);
  });

  it('still reaches running shares and receiving with nothing selected', () => {
    expect(shareOptions('tauri', 'macos', [])).toEqual(['qr']);
    expect(shareOptions('http', 'macos', [])).toEqual(['serverLink']);
  });
});
