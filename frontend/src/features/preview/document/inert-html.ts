/**
 * HTML from a previewed file that can neither run, fetch nor navigate (task 0520): sanitised with
 * DOMPurify, links keep their text and address as a tooltip, and only inline images stay.
 */
import DOMPurify from 'dompurify';
import { PREVIEW_SANITIZE_OPTIONS } from '../../editor/markdown-preview';

const FORBIDDEN_TAGS = [
  'input',
  'button',
  'textarea',
  'select',
  'area',
  'picture',
  'source',
  'video',
  'audio',
  'track',
  'link',
  'base',
  'meta',
];
const FORBIDDEN_ATTRIBUTES = [
  'srcset',
  'poster',
  'background',
  'action',
  'formaction',
  'xlink:href',
];

const INLINE_IMAGE = /^data:image\/(png|jpeg|gif|webp);base64,/i;

export function inertHtml(
  html: string,
  attachments: ReadonlyMap<string, string> = new Map(),
  inlineImages: ReadonlyMap<string, string> = new Map(),
): string {
  const fragment = DOMPurify.sanitize(html, {
    ...PREVIEW_SANITIZE_OPTIONS,
    FORBID_TAGS: [...PREVIEW_SANITIZE_OPTIONS.FORBID_TAGS, ...FORBIDDEN_TAGS],
    FORBID_ATTR: [...PREVIEW_SANITIZE_OPTIONS.FORBID_ATTR, ...FORBIDDEN_ATTRIBUTES],
    // As the shared one, plus notebook attachments and mail `cid:` images, resolved below.
    ALLOWED_URI_REGEXP: /^(?:(?:https?|mailto|attachment|cid):|[^a-z]|[a-z+.-]+(?:[^a-z+.\-:]|$))/i,
    RETURN_DOM_FRAGMENT: true,
  });
  for (const link of fragment.querySelectorAll('[href]')) {
    const href = link.getAttribute('href') ?? '';
    link.removeAttribute('href');
    link.setAttribute('title', href);
  }
  for (const element of fragment.querySelectorAll('[src]')) {
    const src = element.getAttribute('src') ?? '';
    const resolved = src.startsWith('attachment:')
      ? attachments.get(src.slice('attachment:'.length))
      : src.startsWith('cid:')
        ? inlineImages.get(src.slice('cid:'.length))
        : src;
    if (element.localName === 'img' && resolved !== undefined && INLINE_IMAGE.test(resolved))
      element.setAttribute('src', resolved);
    else element.replaceWith(element.getAttribute('alt') ?? '');
  }
  const container = document.createElement('div');
  container.append(fragment);
  return container.innerHTML;
}
