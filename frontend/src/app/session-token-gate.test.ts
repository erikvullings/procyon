import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { fetchMutator } from '../api/fetch-mutator';
import { getSessionToken, resetSessionTokenForTests } from '../api/session-token';
import { SessionTokenGate } from './session-token-gate';

let root: HTMLElement;

beforeEach(() => {
  root = document.createElement('div');
  document.body.appendChild(root);
  resetSessionTokenForTests();
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
  resetSessionTokenForTests();
  vi.restoreAllMocks();
});

function mountGate(childText = 'gated content', onReady?: () => void) {
  m.mount(root, {
    view: () =>
      m(SessionTokenGate, {
        children: () => m('div', childText),
        ...(onReady === undefined ? {} : { onReady }),
      }),
  });
  m.redraw.sync();
}

function jsonResponse(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'content-type': 'application/json' },
  });
}

describe('SessionTokenGate', () => {
  it('renders nothing while probing whether the server requires a token', () => {
    vi.stubGlobal('fetch', vi.fn().mockReturnValue(new Promise(() => undefined)));
    mountGate();

    expect(root.textContent).toBe('');
  });

  it('steps aside and renders the gated content when the probe succeeds unauthenticated (dev mode)', async () => {
    const onReady = vi.fn();
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(jsonResponse(200, { runtimeKind: 'browserServer' })),
    );
    mountGate('gated content', onReady);

    await vi.waitFor(() => expect(root.textContent).toContain('gated content'));
    expect(onReady).toHaveBeenCalledOnce();
  });

  it('prompts for a token when the probe is rejected as unauthorized', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(jsonResponse(401, { code: 'unauthorized', message: 'nope' })),
    );
    mountGate();

    await vi.waitFor(() => expect(root.textContent).toContain('Sign in to fm-server'));
    expect(root.textContent).not.toContain('gated content');
  });

  it('renders the gated content immediately, without probing, when a token is already stored', () => {
    const fetchSpy = vi.fn().mockResolvedValue(jsonResponse(200, {}));
    vi.stubGlobal('fetch', fetchSpy);
    sessionStorage.setItem('fm.sessionToken', 'existing-token');

    mountGate();

    expect(root.textContent).toContain('gated content');
    expect(fetchSpy).not.toHaveBeenCalled();
  });

  it('exchanges the entered pairing code for a device token and reveals the gated content', async () => {
    const fetchSpy = vi
      .fn()
      .mockResolvedValueOnce(jsonResponse(401, { code: 'unauthorized', message: 'nope' }))
      .mockResolvedValueOnce(
        jsonResponse(200, {
          token: 'v2.d.device-token',
          device: { id: 'x', name: 'Browser', issuedUnix: 1, revoked: false },
        }),
      );
    vi.stubGlobal('fetch', fetchSpy);
    mountGate();
    await vi.waitFor(() => expect(root.textContent).toContain('Sign in to fm-server'));

    const input = root.querySelector('input') as HTMLInputElement;
    input.value = '123456';
    input.dispatchEvent(new InputEvent('input', { bubbles: true }));
    m.redraw.sync();

    root
      .querySelector('form')
      ?.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    await vi.waitFor(() => expect(root.textContent).toContain('gated content'));

    expect(getSessionToken()).toBe('v2.d.device-token');
    const [url, init] = fetchSpy.mock.calls[1] as [string, RequestInit];
    expect(url).toContain('/api/v1/auth/pair');
    expect(JSON.parse(String(init.body))).toMatchObject({ code: '123456' });
  });

  it('shows an error and keeps the prompt when the pairing code is refused', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(jsonResponse(401, { code: 'unauthorized', message: 'nope' })),
    );
    mountGate();
    await vi.waitFor(() => expect(root.textContent).toContain('Sign in to fm-server'));
    const input = root.querySelector('input') as HTMLInputElement;
    input.value = '000000';
    input.dispatchEvent(new InputEvent('input', { bubbles: true }));
    m.redraw.sync();
    root
      .querySelector('form')
      ?.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    await vi.waitFor(() => expect(root.textContent).toContain('rejected that code'));

    expect(getSessionToken()).toBeUndefined();
    expect(root.textContent).not.toContain('gated content');
  });

  it('does not submit an empty or whitespace-only token', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(jsonResponse(401, { code: 'unauthorized', message: 'nope' })),
    );
    mountGate();
    await vi.waitFor(() => expect(root.textContent).toContain('Sign in to fm-server'));

    root
      .querySelector('form')
      ?.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    m.redraw.sync();

    expect(getSessionToken()).toBeUndefined();
    expect(root.textContent).toContain('Sign in to fm-server');
  });

  it('clears the token and re-prompts with an error after a 401 response once authenticated', async () => {
    sessionStorage.setItem('fm.sessionToken', 'stale-token');
    mountGate();
    expect(root.textContent).toContain('gated content');

    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(jsonResponse(401, { code: 'unauthorized', message: 'nope' })),
    );
    await fetchMutator('/api/v1/workspaces', {}).catch(() => undefined);
    m.redraw.sync();

    expect(getSessionToken()).toBeUndefined();
    expect(root.textContent).toContain('Sign in to fm-server');
    expect(root.textContent).toContain('rejected that code');
  });
});
