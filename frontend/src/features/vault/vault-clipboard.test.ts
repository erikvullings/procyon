import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { createSecretClipboard } from './vault-clipboard';

function client() {
  return {
    copyVaultSecret: vi.fn(async () => undefined),
    clearVaultSecret: vi.fn(async () => undefined),
  };
}

describe('createSecretClipboard', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('clears a copied secret after the timeout', async () => {
    const host = client();
    await createSecretClipboard(1000).copy(host, 's');
    await vi.advanceTimersByTimeAsync(999);
    expect(host.clearVaultSecret).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(host.clearVaultSecret).toHaveBeenCalledWith('s');
  });

  it('tries again on focus when the host refused to clear', async () => {
    const host = client();
    host.clearVaultSecret.mockRejectedValueOnce(new Error('not focused'));
    await createSecretClipboard(1000).copy(host, 's');
    await vi.advanceTimersByTimeAsync(1000);

    window.dispatchEvent(new Event('focus'));
    await vi.advanceTimersByTimeAsync(0);

    expect(host.clearVaultSecret.mock.calls).toEqual([['s'], ['s']]);
  });

  it('restarts the timeout for the latest copy', async () => {
    const host = client();
    const clipboard = createSecretClipboard(1000);
    await clipboard.copy(host, 'first');
    await vi.advanceTimersByTimeAsync(600);
    await clipboard.copy(host, 'second');
    await vi.advanceTimersByTimeAsync(1000);
    expect(host.clearVaultSecret.mock.calls).toEqual([['second']]);
  });

  it('clears at once when asked, as on locking, and only once', async () => {
    const host = client();
    const clipboard = createSecretClipboard(1000);
    await clipboard.copy(host, 's');
    await clipboard.clearNow();
    await vi.advanceTimersByTimeAsync(2000);
    expect(host.clearVaultSecret).toHaveBeenCalledTimes(1);
  });
});
