import { describe, expect, it } from 'vitest';

import { dropFile, hasDroppableText, readDroppedText, textFileName } from './dropped-text';

function transfer(data: Record<string, string>): DataTransfer {
  return {
    types: Object.keys(data),
    getData: (type: string) => data[type] ?? '',
  } as unknown as DataTransfer;
}

describe('dropped text and links', () => {
  it('recognises text and links, but not files or in-app drags', () => {
    expect(hasDroppableText(transfer({ 'text/plain': 'a' }))).toBe(true);
    expect(hasDroppableText(transfer({ 'text/uri-list': 'https://example.com' }))).toBe(true);
    expect(hasDroppableText(transfer({ 'text/plain': 'a', Files: '' }))).toBe(false);
    expect(
      hasDroppableText(transfer({ 'text/plain': 'a', 'application/x-fm-locations': 'internal' })),
    ).toBe(false);
    expect(hasDroppableText(null)).toBe(false);
  });

  it('reads the first link of a URI list, else the text', () => {
    expect(
      readDroppedText(
        transfer({ 'text/uri-list': '# c\r\nhttps://example.com/a\r\n', 'text/plain': 'x' }),
      ),
    ).toEqual({ kind: 'url', url: 'https://example.com/a' });
    expect(readDroppedText(transfer({ 'text/plain': 'hello' }))).toEqual({
      kind: 'text',
      text: 'hello',
    });
    expect(readDroppedText(transfer({ 'text/plain': '  \n ' }))).toBeUndefined();
  });

  it('never makes a link file for a script or local address', () => {
    expect(readDroppedText(transfer({ 'text/uri-list': 'javascript:alert(1)' }))).toEqual({
      kind: 'text',
      text: 'javascript:alert(1)',
    });
    expect(readDroppedText(transfer({ 'text/uri-list': 'file:///C:/x' }))?.kind).toBe('text');
  });

  it('names a text file from a portable form of its first line', () => {
    expect(textFileName('\n  Shopping: a/b? <1>  \nmilk')).toBe('Shopping a b 1');
    expect(textFileName('CON')).toBe('_CON');
    expect(textFileName('com1.backup')).toBe('_com1.backup');
    expect(textFileName('...')).toBe('Dropped text');
    expect(textFileName('x'.repeat(60))).toBe('x'.repeat(40));
    expect(textFileName('😀'.repeat(60))).toBe('😀'.repeat(40));
    expect(textFileName('trailing. . ')).toBe('trailing');
  });

  it('proposes a .txt for text', () => {
    expect(dropFile({ kind: 'text', text: 'Hi\nthere' }, 'linux', false)).toEqual({
      name: 'Hi.txt',
      content: 'Hi\nthere',
    });
  });

  it('proposes the link file of the platform', () => {
    const dropped = { kind: 'url', url: 'https://example.com/a?x=1&y=<2>' } as const;
    const mac = dropFile(dropped, 'macos', false);
    expect(mac.name).toBe('example.com.webloc');
    expect(mac.content).toContain('<string>https://example.com/a?x=1&amp;y=%3C2%3E</string>');
    expect(dropFile(dropped, 'windows', false)).toEqual({
      name: 'example.com.url',
      content: '[InternetShortcut]\r\nURL=https://example.com/a?x=1&y=%3C2%3E\r\n',
    });
    const linux = dropFile(dropped, 'linux', false);
    expect(linux.name).toBe('example.com.desktop');
    expect(linux.content).toBe(
      '[Desktop Entry]\nVersion=1.0\nType=Link\nName=example.com\nURL=https://example.com/a?x=1&y=%3C2%3E\n',
    );
  });

  it('downloads a link to a file when asked', () => {
    const url = 'https://example.com/files/My%20photo.jpg?size=2';
    expect(dropFile({ kind: 'url', url }, 'windows', true)).toEqual({
      name: 'My photo.jpg',
      sourceUrl: 'https://example.com/files/My%20photo.jpg?size=2',
    });
  });

  it('makes a link for a page even when asked to download', () => {
    for (const url of ['https://example.com/', 'https://example.com/a', 'mailto:a@example.com']) {
      expect(dropFile({ kind: 'url', url }, 'linux', true).sourceUrl).toBeUndefined();
    }
  });
});
