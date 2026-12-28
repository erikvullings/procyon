import m from 'mithril';
import {
  BufferGeometry,
  Group,
  Line,
  LineBasicMaterial,
  Mesh,
  MeshBasicMaterial,
  Points,
  PointsMaterial,
  Texture,
} from 'three';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../../../api/client/mock-file-manager-client';
import { resolvePreviewKind } from '../content-preview';
import { checkModel, isLocalResource, MAX_MODEL_ELEMENTS } from './model-guard';
import { disposeObject, loadModel } from './model-scene';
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

  it('decides between text and binary STL as the parser does', () => {
    const stl = new Uint8Array(200);
    stl.set(encode('      solid part'));
    new DataView(stl.buffer).setUint32(80, 0xffffffff, true);
    expect(() => checkModel('stl', stl)).toThrow('unreadable');
  });

  it('refuses text STL that the parser would scan over and over', () => {
    const facet = 'facet normal 0 0 1\nouter loop\nvertex 0 0 0\nendloop\nendfacet\n';
    const solid = `solid a\n${facet.repeat(100)}endsolid a\n`;
    expect(checkModel('stl', encode(solid.repeat(3))).external).toBe(false);
    for (const hostile of [
      'solid '.repeat(100),
      `solid a\n${'facet '.repeat(100)}endsolid`,
      `solid a\nfacet\nvertex${' '.repeat(1000)}x\nendfacet\nendsolid`,
    ])
      expect(() => checkModel('stl', encode(hostile))).toThrow('tooComplex');
  });

  it('refuses glTF counts that are not non-negative integers', () => {
    for (const accessors of [
      [{ count: -MAX_MODEL_ELEMENTS }, { count: MAX_MODEL_ELEMENTS * 2 }],
      [{ count: '1000000000' }],
      [{ count: 1.5 }],
      [{}],
      [{ count: 1, sparse: { count: -1 } }],
      { 0: { count: 1e12 } },
    ])
      expect(() => checkModel('gltf', encode(JSON.stringify({ accessors })))).toThrow('unreadable');
  });

  it('releases points, lines and image bitmaps too', () => {
    const close = vi.fn();
    const map = new Texture({ close } as unknown as HTMLImageElement);
    const parts = [
      new Points(new BufferGeometry(), new PointsMaterial()),
      new Line(new BufferGeometry(), new LineBasicMaterial()),
      new Mesh(new BufferGeometry(), new MeshBasicMaterial({ map })),
    ];
    const disposals = parts.flatMap((part) => [
      vi.spyOn(part.geometry, 'dispose'),
      vi.spyOn(part.material, 'dispose'),
    ]);
    disposeObject(new Group().add(...parts));
    for (const dispose of disposals) expect(dispose).toHaveBeenCalled();
    expect(close).toHaveBeenCalled();
  });

  it.each(['glb', 'gltf', 'stl', 'obj'] as const)('rejects a damaged %s', async (format) => {
    await expect(loadModel(format, encode('not a model'))).rejects.toThrow('unreadable');
  });
});
