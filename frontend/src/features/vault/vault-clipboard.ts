import type { VaultClient } from '../../api/client/vault-client';

/** How long a copied secret stays on the clipboard. */
export const CLIPBOARD_TIMEOUT_MS = 30_000;

type ClipboardHost = Pick<VaultClient, 'copyVaultSecret' | 'clearVaultSecret'>;

/** Copies secrets and takes them off the clipboard again, also after the dialog has closed. */
export function createSecretClipboard(timeoutMs = CLIPBOARD_TIMEOUT_MS) {
  let pending:
    | { readonly clear: () => Promise<void>; readonly timer: ReturnType<typeof setTimeout> }
    | undefined;

  async function clearNow(): Promise<void> {
    const current = pending;
    if (current === undefined) return;
    clearTimeout(current.timer);
    try {
      await current.clear();
      if (pending === current) pending = undefined;
    } catch {
      // A browser refuses while its window is not focused: try again when it is.
      window.addEventListener('focus', () => void clearNow(), { once: true });
    }
  }

  return {
    clearNow,
    async copy(host: ClipboardHost, value: string): Promise<void> {
      await host.copyVaultSecret(value);
      if (pending !== undefined) clearTimeout(pending.timer);
      pending = {
        clear: () => host.clearVaultSecret(value),
        timer: setTimeout(() => void clearNow(), timeoutMs),
      };
    },
  };
}

export const secretClipboard = createSecretClipboard();
