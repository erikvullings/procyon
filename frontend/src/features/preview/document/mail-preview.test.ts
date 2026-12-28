import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../../../api/client/mock-file-manager-client';
import { mailAttachmentsRoot } from '../../navigation/archive-location';
import { resolvePreviewKind } from '../content-preview';
import { inertHtml, MAX_IMAGE_USES, MAX_SUBSTITUTED_CHARS } from './inert-html';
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

describe('mail preview', () => {
  it.each(['a.eml', 'a.MSG'])('claims %s', (name) => {
    expect(resolvePreviewKind(mockEntry(name))).toBe('mail');
  });

  it('shows headers, attachments and an inert body', async () => {
    const { controller } = mountPreview(root, new MockFileManagerClient(), 'note.eml');
    await vi.waitFor(() => {
      m.redraw.sync();
      expect(root.textContent).toContain('Specimen message');
    });
    expect(root.textContent).toContain('ada@example.com');
    expect(root.textContent).toContain('figures.csv');
    const images = [...root.querySelectorAll('img')].map((image) => image.getAttribute('src'));
    expect(images).toHaveLength(1);
    expect(images[0]).toMatch(/^data:image\/png;base64,/);
    expect(root.innerHTML).not.toContain('<script');
    expect(root.querySelector('a[href]')).toBeNull();
    controller.dispose();
  });

  it('drops a cid image the message does not carry', () => {
    expect(inertHtml('<img src="cid:none" alt="gone">')).toBe('gone');
  });

  it('substitutes one inline image only so often and only so much in all', () => {
    const count = (html: string) => html.split('<img').length - 1;
    const small = new Map([['a', 'data:image/png;base64,AAAA']]);
    const repeated = '<img src="cid:a" alt="x">'.repeat(MAX_IMAGE_USES + 5);
    expect(count(inertHtml(repeated, new Map(), small))).toBe(MAX_IMAGE_USES);
    const large = `data:image/png;base64,${'A'.repeat(MAX_SUBSTITUTED_CHARS * 0.4)}`;
    const many = new Map(['a', 'b', 'c'].map((id) => [id, large]));
    const html = '<img src="cid:a"><img src="cid:b"><img src="cid:c" alt="left out">';
    expect(count(inertHtml(html, new Map(), many))).toBe(2);
    expect(inertHtml(html, new Map(), many)).toContain('left out');
  });

  it('lists attachments of local files only', () => {
    const local = {
      ...mockEntry('a.eml'),
      location: { providerId: 'local', uri: 'file:///C:/mail/a.eml' },
    };
    expect(mailAttachmentsRoot(local)).toEqual({
      providerId: 'archive',
      uri: 'archive:///C:/mail/a.eml!/',
    });
    expect(mailAttachmentsRoot(mockEntry('a.eml'))).toBeUndefined();
  });
});
