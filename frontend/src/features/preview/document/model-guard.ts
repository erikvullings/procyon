/**
 * What is checked before a 3D file reaches its parser (task 0520): no reference leaves the file,
 * and no declared count asks for more memory than the file can justify.
 */

export type ModelFormat = 'glb' | 'gltf' | 'stl' | 'obj';

/** Most elements the accessors of a glTF may declare together. */
export const MAX_MODEL_ELEMENTS = 20_000_000;

export class ModelError extends Error {
  readonly reason: 'unreadable' | 'tooComplex';

  constructor(reason: 'unreadable' | 'tooComplex') {
    super(reason);
    this.reason = reason;
  }
}

/** Only data the file itself carries is loaded; `blob:` is what the loader makes of it. */
export function isLocalResource(url: string): boolean {
  return /^(data|blob):/i.test(url);
}

const GLB_MAGIC = 0x46546c67;
const GLB_JSON_CHUNK = 0x4e4f534a;

function gltfJson(format: 'glb' | 'gltf', bytes: Uint8Array): unknown {
  let json = bytes;
  if (format === 'glb') {
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    if (
      bytes.length < 20 ||
      view.getUint32(0, true) !== GLB_MAGIC ||
      view.getUint32(16, true) !== GLB_JSON_CHUNK
    )
      throw new ModelError('unreadable');
    const length = view.getUint32(12, true);
    if (length > bytes.length - 20) throw new ModelError('unreadable');
    json = bytes.subarray(20, 20 + length);
  }
  try {
    return JSON.parse(new TextDecoder().decode(json));
  } catch {
    throw new ModelError('unreadable');
  }
}

/** Longest whitespace run, and most `solid`s or `facet`s still open, in a text STL. */
const MAX_STL_BLANKS = 64;
const MAX_STL_UNCLOSED = 16;

/** As three's `STLLoader` decides: the size fits the face count, or no `solid` near the start. */
function isBinaryStl(bytes: Uint8Array, faces: number): boolean {
  if (faces * 50 + 84 === bytes.length) return true;
  return ![0, 1, 2, 3, 4].some((offset) =>
    [...'solid'].every((char, index) => bytes[offset + index] === char.charCodeAt(0)),
  );
}

/** The parser's lazy and whitespace patterns are quadratic on unclosed blocks and long blanks. */
function checkTextStl(text: string): void {
  if (new RegExp(`\\s{${MAX_STL_BLANKS + 1}}`).test(text)) throw new ModelError('tooComplex');
  const open = { solid: 0, facet: 0 };
  for (const [, closed, opened] of text.matchAll(/end(solid|facet)|(solid|facet)/g)) {
    if (closed === 'solid') open.solid = open.facet = 0;
    else if (closed === 'facet') open.facet = 0;
    else if (++open[opened as keyof typeof open] > MAX_STL_UNCLOSED)
      throw new ModelError('tooComplex');
  }
}

/** A count sizes an array in the parser, so anything but a whole number from 0 up is refused. */
function count(value: unknown): number {
  if (typeof value !== 'number' || !Number.isInteger(value) || value < 0)
    throw new ModelError('unreadable');
  return value;
}

function list(value: unknown, key: string): readonly Record<string, unknown>[] {
  const found = (value as Record<string, unknown> | null)?.[key];
  return Array.isArray(found)
    ? found.filter((item): item is Record<string, unknown> => typeof item === 'object' && !!item)
    : [];
}

/** Whether the file names resources outside itself (which are then not loaded).
 * @throws {ModelError} when it is damaged or declares too much. */
export function checkModel(format: ModelFormat, bytes: Uint8Array): { external: boolean } {
  if (format === 'obj') {
    // Material libraries are never fetched.
    return { external: /^[ \t]*mtllib\s/m.test(new TextDecoder().decode(bytes)) };
  }
  if (format === 'stl') {
    // The parser rejects anything shorter than a binary header.
    if (bytes.length < 84) return { external: false };
    const faces = new DataView(bytes.buffer, bytes.byteOffset).getUint32(80, true);
    if (!isBinaryStl(bytes, faces)) checkTextStl(new TextDecoder().decode(bytes));
    else if (faces * 50 + 84 > bytes.length) throw new ModelError('unreadable');
    return { external: false };
  }
  const json = gltfJson(format, bytes);
  // An object with numbered keys would be indexed by the parser like an array.
  const accessors: unknown = (json as Record<string, unknown> | null)?.accessors ?? [];
  if (!Array.isArray(accessors)) throw new ModelError('unreadable');
  let elements = 0;
  for (const accessor of accessors as readonly unknown[]) {
    const { count: declared, sparse } = (accessor ?? {}) as Record<string, unknown>;
    elements += count(declared);
    if (sparse !== undefined) elements += count((sparse as Record<string, unknown> | null)?.count);
  }
  if (elements > MAX_MODEL_ELEMENTS) throw new ModelError('tooComplex');
  const external = [...list(json, 'buffers'), ...list(json, 'images')].some(
    ({ uri }) => typeof uri === 'string' && !/^data:/i.test(uri),
  );
  return { external };
}
