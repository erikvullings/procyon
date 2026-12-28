/** Turning text or a link dragged from another application into a new file (task 0528). */

import type { RuntimeCapabilities } from '../../models';

export type DroppedText =
  | { readonly kind: 'text'; readonly text: string }
  | { readonly kind: 'url'; readonly url: string };

export interface DroppedFile {
  readonly name: string;
  /** Text written into the new file. */
  readonly content?: string;
  /** Downloaded into the new file instead. */
  readonly sourceUrl?: string;
}

/** Set on every drag that starts inside the app. */
const INTERNAL_DRAG_TYPE = 'application/x-fm-locations';
/** Larger text would not fit a request to the backend. */
export const MAX_DROPPED_TEXT_LENGTH = 500_000;
const MAX_NAME_LENGTH = 40;
const LINK_PROTOCOLS = new Set(['http:', 'https:', 'ftp:', 'mailto:']);

/** Readable during `dragover`, where only the types of a drag are visible. */
export function hasDroppableText(dataTransfer: DataTransfer | null | undefined): boolean {
  const types = dataTransfer?.types;
  if (types === undefined || types.includes('Files') || types.includes(INTERNAL_DRAG_TYPE)) {
    return false;
  }
  return types.includes('text/plain') || types.includes('text/uri-list');
}

function linkUrl(value: string): URL | undefined {
  try {
    const url = new URL(value.trim());
    return LINK_PROTOCOLS.has(url.protocol) ? url : undefined;
  } catch {
    return undefined;
  }
}

export function readDroppedText(dataTransfer: DataTransfer): DroppedText | undefined {
  if (!hasDroppableText(dataTransfer)) return undefined;
  const link = dataTransfer
    .getData('text/uri-list')
    .split(/\r?\n/u)
    .find((line) => line.trim() !== '' && !line.startsWith('#'));
  const url = link === undefined ? undefined : linkUrl(link);
  if (url !== undefined) return { kind: 'url', url: url.href };
  const text = dataTransfer.getData('text/plain') || (link ?? '');
  return text.trim() === '' ? undefined : { kind: 'text', text };
}

/** A name every supported file system accepts, at most 40 characters. */
export function textFileName(text: string): string {
  const firstLine = text.split(/\r?\n/u).find((line) => line.trim() !== '') ?? '';
  const cleaned = Array.from(
    firstLine
      .replace(/[<>:"/\\|?*\p{Cc}]+/gu, ' ')
      .replace(/\s+/gu, ' ')
      .trim(),
  )
    .slice(0, MAX_NAME_LENGTH)
    .join('')
    .replace(/^[. ]+|[. ]+$/gu, '');
  if (cleaned === '') return 'Dropped text';
  return /^(con|prn|aux|nul|com\d|lpt\d)(\.|$)/iu.test(cleaned) ? `_${cleaned}` : cleaned;
}

function downloadName(url: URL): string | undefined {
  if (url.protocol !== 'http:' && url.protocol !== 'https:') return undefined;
  const segment = url.pathname.split('/').pop() ?? '';
  let decoded: string;
  try {
    decoded = decodeURIComponent(segment);
  } catch {
    decoded = segment;
  }
  const dot = decoded.lastIndexOf('.');
  if (dot <= 0 || !/^[a-z0-9]{1,8}$/iu.test(decoded.slice(dot + 1))) return undefined;
  const stem = textFileName(decoded.slice(0, dot));
  return `${stem}${decoded.slice(dot)}`;
}

function escapeXml(value: string): string {
  return value.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;');
}

function linkFile(url: URL, platform: RuntimeCapabilities['platform']): DroppedFile {
  const title = textFileName(url.hostname.replace(/^www\./u, '') || url.pathname);
  // `URL.href` percent-encodes line breaks and angle brackets, so a link cannot add lines.
  const href = url.href.replaceAll('<', '%3C').replaceAll('>', '%3E');
  if (platform === 'macos') {
    return {
      name: `${title}.webloc`,
      content: `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
\t<key>URL</key>
\t<string>${escapeXml(href)}</string>
</dict>
</plist>
`,
    };
  }
  if (platform === 'windows') {
    return { name: `${title}.url`, content: `[InternetShortcut]\r\nURL=${href}\r\n` };
  }
  return {
    name: `${title}.desktop`,
    content: `[Desktop Entry]\nVersion=1.0\nType=Link\nName=${title}\nURL=${href}\n`,
  };
}

/** What to create for a drop; `download` is the person holding the download modifier. */
export function dropFile(
  dropped: DroppedText,
  platform: RuntimeCapabilities['platform'],
  download: boolean,
): DroppedFile {
  if (dropped.kind === 'text') {
    return { name: `${textFileName(dropped.text)}.txt`, content: dropped.text };
  }
  const url = new URL(dropped.url);
  const fileName = download ? downloadName(url) : undefined;
  return fileName === undefined ? linkFile(url, platform) : { name: fileName, sourceUrl: url.href };
}
