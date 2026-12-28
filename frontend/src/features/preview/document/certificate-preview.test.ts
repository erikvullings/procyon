import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MOCK_P12_PASSWORD } from '../../../api/client/mock-document-preview-client';
import { MockFileManagerClient } from '../../../api/client/mock-file-manager-client';
import { resolvePreviewKind } from '../content-preview';
import { mockEntry, mountPreview } from './test-host';

let root: HTMLElement;

beforeEach(() => {
  root = document.createElement('div');
  document.body.append(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

const shown = (text: string) =>
  vi.waitFor(() => {
    m.redraw.sync();
    expect(root.textContent).toContain(text);
  });

function unlock(password: string): void {
  const input = root.querySelector('input[type=password]') as HTMLInputElement;
  input.value = password;
  input.dispatchEvent(new Event('input'));
  root.querySelector('form')?.dispatchEvent(new Event('submit', { cancelable: true }));
}

describe('certificate preview', () => {
  it.each(['a.pem', 'a.CRT', 'a.cer', 'a.der', 'a.p12', 'a.pfx'])('claims %s', (name) => {
    expect(resolvePreviewKind(mockEntry(name))).toBe('certificate');
  });

  it('shows the public facts of a certificate', async () => {
    const { controller } = mountPreview(root, new MockFileManagerClient(), 'Work-certificate.pem');
    await shown('CN=specimen.example');
    expect(root.textContent).toContain('77:85:DA');
    expect(root.textContent).not.toContain('BEGIN');
    controller.dispose();
  });

  it('asks for the password of an archive and forgets it', async () => {
    const { controller } = mountPreview(root, new MockFileManagerClient(), 'Work-identity.p12');
    await shown('protected with a password');
    unlock('wrong');
    await shown('does not open');
    expect((root.querySelector('input') as HTMLInputElement).value).toBe('');
    unlock(MOCK_P12_PASSWORD);
    await shown('private key, which is never shown');
    expect(root.textContent).not.toContain(MOCK_P12_PASSWORD);
    controller.dispose();
  });
});
