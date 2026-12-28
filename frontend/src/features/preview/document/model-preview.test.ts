import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../../../api/client/mock-file-manager-client';
import { resolvePreviewKind } from '../content-preview';
import { checkModel, isLocalResource, MAX_MODEL_ELEMENTS } from './model-guard';
import { loadModel } from './model-scene';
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

const encode = (text: string) => new TextEncoder().encode(text);

describe('3D preview', () => {
  it.each(['a.glb', 'a.GLTF', 'a.stl', 'a.obj'])('claims %s', (name) => {
    expect(resolvePreviewKind(mockEntry(name))).toBe('model');
  });

  it.each(['Work-part.stl', 'Work-shape.obj', 'Work-scene.gltf'])('reads %s', async (name) => {
    const { controller } = mountPreview(root, new MockFileManagerClient(), name);
    await vi.waitFor(
      () => {
        m.redraw.sync();
        expect(root.textContent).toContain('1 triangles');
      },
      { timeout: 10_000 },
    );
    controller.dispose();
  });

  it('loads nothing that is not in the file', () => {
    expect(isLocalResource('data:application/octet-stream;base64,AA==')).toBe(true);
    for (const url of ['https://example.com/a.bin', 'a.bin', '../b.png', 'file:///etc/passwd'])
      expect(isLocalResource(url)).toBe(false);
    const gltf = { asset: { version: '2.0' }, images: [{ uri: 'https://example.com/a.png' }] };
    expect(checkModel('gltf', encode(JSON.stringify(gltf))).external).toBe(true);
    expect(checkModel('obj', encode('mtllib other.mtl\nv 0 0 0\n')).external).toBe(true);
  });

  it('refuses counts the file cannot hold', () => {
    const stl = new Uint8Array(84);
    new DataView(stl.buffer).setUint32(80, 0xffffffff, true);
    expect(() => checkModel('stl', stl)).toThrow('unreadable');
    const gltf = { accessors: [{ count: MAX_MODEL_ELEMENTS + 1 }] };
    expect(() => checkModel('gltf', encode(JSON.stringify(gltf)))).toThrow('tooComplex');
    expect(() => checkModel('glb', new Uint8Array(30))).toThrow('unreadable');
  });

  it.each(['glb', 'gltf', 'stl', 'obj'] as const)('rejects a damaged %s', async (format) => {
    await expect(loadModel(format, encode('not a model'))).rejects.toThrow('unreadable');
  });
});
