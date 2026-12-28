import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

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

describe('calendar and contacts preview', () => {
  it.each(['a.ics', 'a.VCF'])('claims %s', (name) => {
    expect(resolvePreviewKind(mockEntry(name))).toBe('calendar');
  });

  it('lists events', async () => {
    const { controller } = mountPreview(root, new MockFileManagerClient(), 'Work-calendar.ics');
    await shown('Planning');
    expect(root.textContent).toContain('Room 4');
    controller.dispose();
  });

  it('lists contacts and offers the source text', async () => {
    const { controller, state } = mountPreview(
      root,
      new MockFileManagerClient(),
      'Work-contacts.vcf',
    );
    await shown('Ada Lovelace');
    expect(root.textContent).toContain('ada@example.com');
    (root.querySelector('.fm-document-source') as HTMLButtonElement).click();
    await vi.waitFor(() => expect(state()).toMatchObject({ content: { kind: 'text' } }));
    controller.dispose();
  });

  it('opens as text when a content search led here', async () => {
    const { controller, state } = mountPreview(
      root,
      new MockFileManagerClient(),
      'Work-calendar.ics',
      'Planning',
    );
    await vi.waitFor(() => expect(state()).toMatchObject({ content: { kind: 'text' } }));
    controller.dispose();
  });
});
