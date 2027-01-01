/** The text and byte transforms of the Tools tab (task 0567). Everything runs in the web view. */

/** Standard base64 of `bytes`. */
export function base64Encode(bytes: Uint8Array): string {
  let binary = '';
  // In slices: one argument per byte would overflow the call stack.
  for (let start = 0; start < bytes.length; start += 0x8000)
    binary += String.fromCharCode(...bytes.subarray(start, start + 0x8000));
  return btoa(binary);
}

/** Reads standard or URL-safe base64, also as a data URL; throws on anything else. */
export function base64Decode(text: string): Uint8Array {
  const compact = text
    .trim()
    .replace(/^data:[^,]*;base64,/u, '')
    .replaceAll(/\s+/gu, '')
    .replaceAll('-', '+')
    .replaceAll('_', '/');
  const binary = atob(compact.padEnd(Math.ceil(compact.length / 4) * 4, '='));
  return Uint8Array.from(binary, (character) => character.charCodeAt(0));
}

const SIGNATURES: ReadonlyArray<readonly [mime: string, offset: number, magic: readonly number[]]> =
  [
    ['image/png', 0, [0x89, 0x50, 0x4e, 0x47]],
    ['image/jpeg', 0, [0xff, 0xd8, 0xff]],
    ['image/gif', 0, [0x47, 0x49, 0x46, 0x38]],
    ['image/webp', 8, [0x57, 0x45, 0x42, 0x50]],
  ];

/** The MIME type of the image `bytes` start, when they are a common one. */
export function imageMimeOf(bytes: Uint8Array): string | undefined {
  return SIGNATURES.find(([, offset, magic]) =>
    magic.every((value, index) => bytes[offset + index] === value),
  )?.[0];
}

export const urlEncode = (text: string): string => encodeURIComponent(text);

export const urlDecode = (text: string): string => decodeURIComponent(text);

const JSON_TOKEN = /"(?:\\.|[^"\\])*"|[{}[\],:]|[^\s{}[\],:"]+/gu;

/**
 * Lays JSON out again without reading its values into JavaScript numbers, which would change large
 * integers and long decimals. Throws when `text` is not JSON.
 */
function layOutJson(text: string, indent: string): string {
  JSON.parse(text);
  const tokens = text.match(JSON_TOKEN) ?? [];
  const parts: string[] = [];
  let depth = 0;
  const line = (): string => (indent === '' ? '' : `\n${indent.repeat(depth)}`);
  tokens.forEach((token, index) => {
    const previous = tokens[index - 1];
    if (token === '}' || token === ']') {
      depth -= 1;
      parts.push(previous === '{' || previous === '[' ? token : `${line()}${token}`);
      return;
    }
    if (previous === '{' || previous === '[' || previous === ',') parts.push(line());
    if (token === '{' || token === '[') depth += 1;
    parts.push(token === ':' && indent !== '' ? ': ' : token);
  });
  return parts.join('');
}

export const formatJson = (text: string): string => layOutJson(text, '  ');

export const minifyJson = (text: string): string => layOutJson(text, '');

export type HashAlgorithm = 'SHA-1' | 'SHA-256' | 'SHA-512';

export interface Hash {
  readonly algorithm: HashAlgorithm;
  readonly value: string;
}

const hex = (bytes: Uint8Array): string =>
  Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('');

/** Needs a secure context (the desktop app, localhost or HTTPS), as Web Crypto does. */
export async function hashes(bytes: Uint8Array): Promise<readonly Hash[]> {
  const algorithms: readonly HashAlgorithm[] = ['SHA-1', 'SHA-256', 'SHA-512'];
  return Promise.all(
    algorithms.map(async (algorithm) => ({
      algorithm,
      value: hex(new Uint8Array(await crypto.subtle.digest(algorithm, bytes.slice()))),
    })),
  );
}

/** A version 4 UUID; also where `crypto.randomUUID` is missing (plain HTTP). */
export function newUuid(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  bytes[6] = ((bytes[6] ?? 0) & 0x0f) | 0x40;
  bytes[8] = ((bytes[8] ?? 0) & 0x3f) | 0x80;
  return hex(bytes).replace(/^(.{8})(.{4})(.{4})(.{4})/u, '$1-$2-$3-$4-');
}

/**
 * A Unix time (seconds, or milliseconds from 12 digits on) or a date text such as ISO 8601;
 * `undefined` for anything else.
 */
export function parseTimestamp(text: string): Date | undefined {
  const value = text.trim();
  let date: Date;
  if (/^-?\d+$/u.test(value)) {
    const digits = value.replace('-', '').length;
    date = new Date(Number(value) * (digits >= 12 ? 1 : 1000));
  } else if (/^\d{4}-\d{2}-\d{2}/u.test(value)) date = new Date(value);
  else return undefined;
  return Number.isNaN(date.getTime()) ? undefined : date;
}
