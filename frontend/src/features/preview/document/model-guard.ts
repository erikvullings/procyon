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
    const text = new TextDecoder().decode(bytes.subarray(0, 512)).trimStart();
    if (bytes.length >= 84 && !text.startsWith('solid')) {
      const faces = new DataView(bytes.buffer, bytes.byteOffset).getUint32(80, true);
      if (faces * 50 + 84 > bytes.length) throw new ModelError('unreadable');
    }
    return { external: false };
  }
  const json = gltfJson(format, bytes);
  let elements = 0;
  for (const accessor of list(json, 'accessors')) {
    const count = accessor.count;
    if (typeof count === 'number') elements += count;
  }
  if (elements > MAX_MODEL_ELEMENTS) throw new ModelError('tooComplex');
  const external = [...list(json, 'buffers'), ...list(json, 'images')].some(
    ({ uri }) => typeof uri === 'string' && !/^data:/i.test(uri),
  );
  return { external };
}
