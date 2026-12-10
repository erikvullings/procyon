import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

// `@tauri-apps/api/core` is the Tauri adapter's one runtime dependency; stubbing it lets the
// parity test observe whether a command was sent.
const tauriInvoke = vi.hoisted(() => vi.fn());
vi.mock('@tauri-apps/api/core', () => ({
  Channel: class {
    onmessage: (message: unknown) => void = () => undefined;
  },
  convertFileSrc: (path: string) => path,
  invoke: (...args: unknown[]) => tauriInvoke(...args),
}));
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({}) }));
vi.mock('@tauri-apps/api/webview', () => ({ getCurrentWebview: () => ({}) }));
vi.mock('@tauri-apps/api/app', () => ({ getVersion: async () => '0.0.0' }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: async () => undefined }));
vi.mock('@tauri-apps/plugin-process', () => ({ relaunch: async () => undefined }));

import { HttpFileManagerClient } from './http-file-manager-client';
import { MockFileManagerClient } from './mock-file-manager-client';
import { TauriFileManagerClient } from './tauri-file-manager-client';

type AnyMethod = (...args: unknown[]) => unknown;

/** A value that survives being read, called, spread or awaited, standing in for any argument. */
function dummy(): unknown {
  const target = (): unknown => undefined;
  const proxy: unknown = new Proxy(target, {
    get: (_target, key) => {
      if (key === 'then') return undefined;
      if (key === Symbol.toPrimitive) return () => '';
      if (key === Symbol.iterator) return function* () {};
      return proxy;
    },
    apply: () => proxy,
  });
  return proxy;
}

/** The parameter names of a method, read from its source (kept by the test transform). */
function parameterNames(method: AnyMethod): string[] {
  const source = Function.prototype.toString.call(method);
  const open = source.indexOf('(');
  let depth = 0;
  let close = open;
  for (let index = open; index < source.length; index += 1) {
    const char = source[index];
    if (char === '(') depth += 1;
    if (char === ')') depth -= 1;
    if (depth === 0) {
      close = index;
      break;
    }
  }
  return source
    .slice(open + 1, close)
    .split(',')
    .map((parameter) => parameter.trim().replace(/[=?].*$/, ''))
    .filter((name) => name.length > 0);
}

/** The own and inherited method names of an adapter that take a trailing `signal` parameter. */
function signalMethods(client: object): string[] {
  const names = new Set<string>();
  for (
    let proto: object | null = Object.getPrototypeOf(client);
    proto !== null && proto !== Object.prototype;
    proto = Object.getPrototypeOf(proto)
  ) {
    for (const name of Object.getOwnPropertyNames(proto)) {
      const value = Object.getOwnPropertyDescriptor(proto, name)?.value;
      if (name === 'constructor' || typeof value !== 'function') continue;
      if (parameterNames(value as AnyMethod).at(-1) === 'signal') names.add(name);
    }
  }
  return [...names].sort();
}

function abortedSignal(): AbortSignal {
  const controller = new AbortController();
  controller.abort();
  return controller.signal;
}

/**
 * Calls `name` with dummy arguments and an already-aborted signal. Resolves `'aborted'` when the
 * call rejected with an `AbortError`, `'other'` for any other rejection (the dummy arguments were
 * not valid for the method, so it never got to the transport) and `'resolved'` when it succeeded.
 */
async function callAborted(
  client: object,
  name: string,
): Promise<'aborted' | 'other' | 'resolved'> {
  const method = (client as Record<string, AnyMethod>)[name];
  if (method === undefined) throw new Error(`missing method ${name}`);
  const parameters = parameterNames(method);
  const args = parameters.map((_parameter, index) =>
    index === parameters.length - 1 ? abortedSignal() : dummy(),
  );
  try {
    await method.apply(client, args);
    return 'resolved';
  } catch (error) {
    // Duck-typed: jsdom and Node each have their own `DOMException` class.
    return (error as { name?: unknown } | null)?.name === 'AbortError' ? 'aborted' : 'other';
  }
}

/**
 * Methods that resolve with a fallback instead of rejecting when the request fails or is
 * cancelled. Each is a best-effort decoration lookup: the file list must keep drawing without it.
 */
const SWALLOWS_ABORT: Readonly<Record<string, string>> = {
  getFileIcon: 'icon lookup is cosmetic; a failure or cancel yields no icon',
  getThumbnail: 'thumbnail lookup is cosmetic; a failure or cancel yields no thumbnail',
  getFaceCrop: 'a face crop is cosmetic like a thumbnail; a failure or cancel yields no image',
  getFinderTags: 'Finder tags are optional metadata; failure or cancel yields none',
  getSpotlightComment: 'Spotlight comment is optional metadata; failure or cancel yields none',
};

describe('every adapter method with a signal honours an already-aborted signal', () => {
  beforeEach(() => {
    tauriInvoke.mockReset();
    // Fetch stand-in that behaves like the platform: an aborted signal rejects, anything else is
    // an empty 200.
    vi.stubGlobal(
      'fetch',
      vi.fn(async (_url: unknown, init?: RequestInit) => {
        init?.signal?.throwIfAborted();
        return new Response('{}', { status: 200, headers: { 'content-type': 'application/json' } });
      }),
    );
    tauriInvoke.mockImplementation(async () => ({}));
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('finds the signal-taking methods on each adapter (guards the test itself)', () => {
    expect(signalMethods(new TauriFileManagerClient()).length).toBeGreaterThan(200);
    expect(signalMethods(new HttpFileManagerClient()).length).toBeGreaterThan(200);
  });

  it('never sends a Tauri command, and rejects, once the signal is aborted', async () => {
    const client = new TauriFileManagerClient();
    const resolved: string[] = [];
    let aborted = 0;

    for (const name of signalMethods(client)) {
      tauriInvoke.mockClear();
      const outcome = await callAborted(client, name);
      if (outcome === 'aborted') aborted += 1;
      if (outcome === 'resolved' && !(name in SWALLOWS_ABORT)) resolved.push(name);
      expect(tauriInvoke, `${name} sent a command with an aborted signal`).not.toHaveBeenCalled();
    }

    expect(resolved).toEqual([]);
    expect(aborted).toBeGreaterThan(150);
  }, 60_000);

  it('rejects instead of resolving over HTTP once the signal is aborted', async () => {
    const client = new HttpFileManagerClient();
    const resolved: string[] = [];
    let aborted = 0;

    for (const name of signalMethods(client)) {
      const outcome = await callAborted(client, name);
      if (outcome === 'aborted') aborted += 1;
      if (outcome === 'resolved' && !(name in SWALLOWS_ABORT)) resolved.push(name);
    }

    expect(aborted).toBeGreaterThan(150);
    // Any other method that resolves despite an aborted signal is a regression, named here.
    expect(resolved).toEqual([]);
  }, 60_000);
});

/** Every method name a class (and its bases) defines. */
function methodNames(adapterClass: { readonly prototype: object }): Set<string> {
  const names = new Set<string>();
  for (
    let proto: object | null = adapterClass.prototype;
    proto !== null && proto !== Object.prototype;
    proto = Object.getPrototypeOf(proto)
  ) {
    for (const name of Object.getOwnPropertyNames(proto)) {
      const value = Object.getOwnPropertyDescriptor(proto, name)?.value;
      if (name !== 'constructor' && typeof value === 'function') names.add(name);
    }
  }
  return names;
}

/** Optional `FileManagerClient` members only the desktop host provides; the mock omits them on purpose. */
const DESKTOP_ONLY: ReadonlySet<string> = new Set([
  'rescanSemanticRoot',
  'dismissSemanticFailedSources',
  'quit',
  'openWorkspaceWindow',
  'openViewerWindow',
  'resyncWorkspace',
]);

describe('adapter surface parity', () => {
  it('gives the mock composite every method the HTTP and Tauri adapters implement', () => {
    const mock = methodNames(MockFileManagerClient);

    for (const adapter of [HttpFileManagerClient, TauriFileManagerClient]) {
      const missing = [...methodNames(adapter)].filter(
        (name) => !mock.has(name) && !DESKTOP_ONLY.has(name),
      );
      expect(missing, `${adapter.name} methods the mock lacks`).toEqual([]);
    }
  });
});
