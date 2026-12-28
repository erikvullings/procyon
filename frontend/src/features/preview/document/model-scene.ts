/** Parsing and drawing of 3D files with three.js. Loaded only when such a file is opened. */
import {
  AmbientLight,
  Box3,
  Color,
  DirectionalLight,
  DoubleSide,
  Group,
  LoadingManager,
  Mesh,
  MeshStandardMaterial,
  type Object3D,
  PerspectiveCamera,
  Scene,
  type Texture,
  Vector3,
  WebGLRenderer,
} from 'three';
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js';
import { GLTFLoader } from 'three/examples/jsm/loaders/GLTFLoader.js';
import { OBJLoader } from 'three/examples/jsm/loaders/OBJLoader.js';
import { STLLoader } from 'three/examples/jsm/loaders/STLLoader.js';
import { isLocalResource, ModelError, type ModelFormat } from './model-guard';

export interface LoadedModel {
  readonly object: Object3D;
  readonly triangles: number;
  readonly vertices: number;
}

function material(): MeshStandardMaterial {
  return new MeshStandardMaterial({ color: new Color(0x8899aa), side: DoubleSide });
}

function meshes(object: Object3D): Mesh[] {
  const found: Mesh[] = [];
  object.traverse((child) => {
    if (child instanceof Mesh) found.push(child);
  });
  return found;
}

/** A copy that owns exactly its bytes, as the loaders read a whole `ArrayBuffer`. */
function bufferOf(bytes: Uint8Array): ArrayBuffer {
  return bytes.slice().buffer as ArrayBuffer;
}

async function parse(format: ModelFormat, bytes: Uint8Array): Promise<Object3D> {
  const manager = new LoadingManager();
  manager.setURLModifier((url) => (isLocalResource(url) ? url : 'data:,'));
  if (format === 'stl') {
    const geometry = new STLLoader(manager).parse(bufferOf(bytes));
    return new Mesh(geometry, material());
  }
  if (format === 'obj') {
    const group = new OBJLoader(manager).parse(new TextDecoder().decode(bytes));
    for (const mesh of meshes(group)) mesh.material = material();
    return group;
  }
  const gltf = await new GLTFLoader(manager).parseAsync(bufferOf(bytes), '');
  return gltf.scene ?? new Group();
}

/** @throws {ModelError} when the file cannot be parsed or holds no triangles. */
export async function loadModel(format: ModelFormat, bytes: Uint8Array): Promise<LoadedModel> {
  let object: Object3D;
  try {
    object = await parse(format, bytes);
  } catch {
    throw new ModelError('unreadable');
  }
  let triangles = 0;
  let vertices = 0;
  for (const { geometry } of meshes(object)) {
    const positions = geometry.getAttribute('position')?.count ?? 0;
    vertices += positions;
    triangles += Math.floor((geometry.index?.count ?? positions) / 3);
  }
  if (vertices === 0) {
    disposeObject(object);
    throw new ModelError('unreadable');
  }
  return { object, triangles, vertices };
}

/** Releases every mesh, point cloud and line set under `object`, with its textures. */
export function disposeObject(object: Object3D): void {
  object.traverse((child) => {
    const { geometry, material: used } = child as Partial<Mesh>;
    geometry?.dispose();
    for (const item of [used].flat()) {
      if (item === undefined) continue;
      for (const value of Object.values(item)) {
        if ((value as Texture | null)?.isTexture) disposeTexture(value as Texture);
      }
      item.dispose();
    }
  });
}

function disposeTexture(texture: Texture): void {
  texture.dispose();
  // Textures of a glTF are `ImageBitmap`s, which keep their pixels until closed.
  (texture.image as Partial<ImageBitmap> | null)?.close?.();
}

/** Draws `object` into `host`, redrawing only on change. Returns what releases it, or
 * `undefined` where there is no WebGL. */
export function drawModel(host: HTMLElement, object: Object3D): (() => void) | undefined {
  let renderer: WebGLRenderer;
  try {
    renderer = new WebGLRenderer({ antialias: true, alpha: true });
  } catch {
    return undefined;
  }
  const scene = new Scene();
  const key = new DirectionalLight(0xffffff, 2);
  key.position.set(1, 2, 3);
  scene.add(new AmbientLight(0xffffff, 1), key, object);

  const bounds = new Box3().setFromObject(object);
  const centre = bounds.getCenter(new Vector3());
  const radius = bounds.getSize(new Vector3()).length() / 2 || 1;
  const camera = new PerspectiveCamera(45, 1, radius / 100, radius * 100);
  camera.position.copy(centre).add(new Vector3(1, 0.8, 1).normalize().multiplyScalar(radius * 3));
  const controls = new OrbitControls(camera, renderer.domElement);
  controls.target.copy(centre);
  controls.update();

  const draw = () => renderer.render(scene, camera);
  const resize = () => {
    const width = host.clientWidth || 640;
    const height = host.clientHeight || 480;
    renderer.setPixelRatio(window.devicePixelRatio);
    renderer.setSize(width, height, false);
    camera.aspect = width / height;
    camera.updateProjectionMatrix();
    draw();
  };
  controls.addEventListener('change', draw);
  host.append(renderer.domElement);
  const observer = new ResizeObserver(resize);
  observer.observe(host);
  resize();
  return () => {
    observer.disconnect();
    controls.dispose();
    renderer.dispose();
    renderer.forceContextLoss();
    renderer.domElement.remove();
  };
}
