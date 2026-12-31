import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Connection, OneDriveAuthorizationAttempt } from '../../models';
import { ConnectionsManager, type ConnectionsManagerAttrs } from './connection-editor';

let root: HTMLElement;

function oneDriveConnection(overrides: Partial<Connection> = {}): Connection {
  return {
    id: '11111111-1111-4111-8111-111111111111',
    name: 'Work OneDrive',
    kind: 'oneDrive',
    configuration: {
      kind: 'oneDrive',
      accountHint: 'erik@example.test',
      displayName: null,
      email: null,
      driveType: null,
    },
    hasCredential: false,
    status: 'authenticationRequired',
    rootLocation: 'onedrive://11111111-1111-4111-8111-111111111111/',
    createdAt: '2026-01-01T00:00:00.000Z',
    updatedAt: '2026-01-01T00:00:00.000Z',
    ...overrides,
  };
}

function attrs(overrides: Partial<ConnectionsManagerAttrs> = {}): ConnectionsManagerAttrs {
  return {
    open: true,
    connections: [oneDriveConnection()],
    credentialStorage: 'keychain',
    savableCredentials: 0,
    onSaveCredentials: vi.fn().mockResolvedValue(undefined),
    onRefresh: vi.fn().mockResolvedValue(undefined),
    onClose: vi.fn(),
    onSave: vi.fn(),
    onDelete: vi.fn(),
    onConnect: vi.fn(),
    onDisconnect: vi.fn(),
    onTest: vi.fn(),
    onProbeHostKey: vi.fn(),
    onAcceptHostKey: vi.fn(),
    onPreviewSshConfig: vi.fn(),
    onImportSshConfig: vi.fn(),
    onListOneDriveDrives: vi.fn().mockResolvedValue({ options: [] }),
    onBeginOneDriveAuthorization: vi.fn().mockResolvedValue({
      attemptId: 'attempt-1',
      authorizationUrl: 'https://login.microsoftonline.com/common/oauth2/v2.0/authorize',
    }),
    onGetOneDriveAuthorizationAttempt: vi.fn(),
    onCancelOneDriveAuthorization: vi.fn(),
    onOneDriveAuthorized: vi.fn(),
    ...overrides,
  };
}

function mount(componentAttrs: ConnectionsManagerAttrs): void {
  m.mount(root, { view: () => m(ConnectionsManager, componentAttrs) });
  m.redraw.sync();
}

function button(label: string): HTMLButtonElement {
  const found = [...root.querySelectorAll<HTMLButtonElement>('button')].find(
    (candidate) => candidate.textContent?.trim() === label,
  );
  if (found === undefined) throw new Error(`button "${label}" not found`);
  return found;
}

async function flush(): Promise<void> {
  await Promise.resolve();
  await Promise.resolve();
  m.redraw.sync();
}

beforeEach(() => {
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
  vi.useRealTimers();
});

describe('ConnectionsManager credential storage', () => {
  it('says where saved credentials live and warns when they last one session only', async () => {
    mount(attrs({ credentialStorage: 'encryptedFile' }));
    await flush();
    expect(root.textContent).toContain('kept in an encrypted file');
    expect(root.querySelector('.fm-connections-storage-warning')).toBeNull();

    mount(attrs({ credentialStorage: 'session' }));
    await flush();
    expect(root.textContent).toContain('this session only');
    expect(root.querySelector('.fm-connections-storage-warning')).not.toBeNull();
  });

  it('offers to save passwords held for this session once a store can take them', async () => {
    const onSaveCredentials = vi.fn().mockRejectedValue(new Error('keyring is locked'));
    mount(attrs({ credentialStorage: 'secretService', savableCredentials: 2, onSaveCredentials }));
    await flush();
    expect(root.textContent).toContain('2 passwords are kept for this session only.');

    root
      .querySelector<HTMLElement>('.fm-connections-savable button, .fm-connections-savable a')
      ?.click();
    await flush();

    expect(onSaveCredentials).toHaveBeenCalledOnce();
    expect(root.textContent).toContain('keyring is locked');
  });
});

describe('ConnectionsManager OneDrive authorization', () => {
  it('opens Microsoft sign-in, reports progress, and applies the authorized account', async () => {
    let resolveAttempt: ((attempt: OneDriveAuthorizationAttempt) => void) | undefined;
    const onGetOneDriveAuthorizationAttempt = vi.fn(
      () =>
        new Promise<OneDriveAuthorizationAttempt>((resolve) => {
          resolveAttempt = resolve;
        }),
    );
    const onOneDriveAuthorized = vi.fn();
    const componentAttrs = attrs({ onGetOneDriveAuthorizationAttempt, onOneDriveAuthorized });
    mount(componentAttrs);
    await flush();

    button('Sign in with Microsoft').click();
    await flush();

    expect(componentAttrs.onBeginOneDriveAuthorization).toHaveBeenCalledWith(
      '11111111-1111-4111-8111-111111111111',
    );
    expect(root.textContent).toContain('Waiting for Microsoft sign-in');

    const authorized = oneDriveConnection({
      hasCredential: true,
      status: 'connected',
      configuration: {
        kind: 'oneDrive',
        accountHint: 'erik@example.test',
        displayName: 'Erik Vullings',
        email: 'erik@example.test',
        driveType: 'business',
      },
    });
    resolveAttempt?.({
      id: 'attempt-1',
      status: { state: 'succeeded', connection: authorized },
    });
    await flush();

    expect(onOneDriveAuthorized).toHaveBeenCalledWith(authorized, false);
    expect(root.textContent).toContain('Microsoft account connected');
  });

  it('shows an actionable localized Conditional Access failure instead of the backend message', async () => {
    const componentAttrs = attrs({
      onGetOneDriveAuthorizationAttempt: vi.fn().mockResolvedValue({
        id: 'attempt-1',
        status: {
          state: 'failed',
          code: 'conditionalAccessRequired',
          message: 'raw backend policy text',
        },
      }),
    });
    mount(componentAttrs);
    await flush();

    button('Sign in with Microsoft').click();
    await flush();

    expect(root.textContent).toContain('Your organization requires another sign-in step');
    expect(root.textContent).not.toContain('raw backend policy text');
  });

  it('cancels a pending authorization attempt', async () => {
    const onGetOneDriveAuthorizationAttempt = vi.fn(
      () => new Promise<OneDriveAuthorizationAttempt>(() => undefined),
    );
    const onCancelOneDriveAuthorization = vi.fn().mockResolvedValue({
      id: 'attempt-1',
      status: { state: 'cancelled' },
    });
    const componentAttrs = attrs({
      onGetOneDriveAuthorizationAttempt,
      onCancelOneDriveAuthorization,
    });
    mount(componentAttrs);
    await flush();

    button('Sign in with Microsoft').click();
    await flush();
    button('Cancel sign-in').click();
    await flush();

    expect(onCancelOneDriveAuthorization).toHaveBeenCalledWith('attempt-1');
    expect(root.textContent).toContain('Microsoft sign-in cancelled');
  });

  it('clears and cancels a pending attempt when the manager closes', async () => {
    const onGetOneDriveAuthorizationAttempt = vi.fn(
      () => new Promise<OneDriveAuthorizationAttempt>(() => undefined),
    );
    const onCancelOneDriveAuthorization = vi.fn().mockResolvedValue({
      id: 'attempt-1',
      status: { state: 'cancelled' },
    });
    const componentAttrs = attrs({
      onGetOneDriveAuthorizationAttempt,
      onCancelOneDriveAuthorization,
    });
    mount(componentAttrs);
    await flush();
    button('Sign in with Microsoft').click();
    await flush();

    button('Close').click();
    await flush();

    expect(onCancelOneDriveAuthorization).toHaveBeenCalledWith('attempt-1');
    expect(root.textContent).not.toContain('Waiting for Microsoft sign-in');
    expect(button('Sign in with Microsoft')).toBeDefined();
  });

  it('cancels a begin result that arrives after the manager closes without polling it', async () => {
    let resolveBegin:
      | ((value: { readonly attemptId: string; readonly authorizationUrl: string }) => void)
      | undefined;
    const onBeginOneDriveAuthorization = vi.fn(
      () =>
        new Promise<{ readonly attemptId: string; readonly authorizationUrl: string }>(
          (resolve) => {
            resolveBegin = resolve;
          },
        ),
    );
    const onGetOneDriveAuthorizationAttempt = vi.fn();
    const onCancelOneDriveAuthorization = vi.fn().mockResolvedValue({
      id: 'attempt-late',
      status: { state: 'cancelled' },
    });
    const componentAttrs = attrs({
      onBeginOneDriveAuthorization,
      onGetOneDriveAuthorizationAttempt,
      onCancelOneDriveAuthorization,
    });
    mount(componentAttrs);
    await flush();
    button('Sign in with Microsoft').click();
    button('Close').click();

    resolveBegin?.({
      attemptId: 'attempt-late',
      authorizationUrl: 'https://login.microsoftonline.com/common/oauth2/v2.0/authorize',
    });
    await flush();

    expect(onCancelOneDriveAuthorization).toHaveBeenCalledWith('attempt-late');
    expect(onGetOneDriveAuthorizationAttempt).not.toHaveBeenCalled();
    expect(root.textContent).not.toContain('Waiting for Microsoft sign-in');
  });
});

describe('ConnectionsManager form editing', () => {
  it.each(['c', 'x', 'v'])(
    'keeps Mod-%s inside text fields without preventing the native clipboard operation',
    async (key) => {
      mount(attrs({ connections: [] }));
      await flush();
      button('New connection…').click();
      m.redraw.sync();
      const input = root.querySelector<HTMLInputElement>('input[type="text"]');
      if (input === null) throw new Error('connection name input not found');
      const documentKeydown = vi.fn();
      document.addEventListener('keydown', documentKeydown);
      const event = new KeyboardEvent('keydown', {
        key,
        metaKey: true,
        bubbles: true,
        cancelable: true,
      });

      input.dispatchEvent(event);
      document.removeEventListener('keydown', documentKeydown);

      expect(event.defaultPrevented).toBe(false);
      expect(documentKeydown).not.toHaveBeenCalled();
    },
  );
});

describe('ConnectionsManager OneDrive drive picker', () => {
  it('lists the drives of a signed-in connection and saves the chosen one', async () => {
    const connection = oneDriveConnection({
      hasCredential: true,
      status: 'connected',
      configuration: { kind: 'oneDrive', email: 'a@example.test' },
    });
    const onListOneDriveDrives = vi.fn().mockResolvedValue({
      options: [
        { label: 'My files', kind: 'myFiles' },
        {
          label: 'Team / Documents',
          kind: 'siteLibrary',
          selection: { driveId: 'b!lib', label: 'Team / Documents' },
        },
      ],
    });
    const onSave = vi.fn().mockResolvedValue({ ok: true, connection });
    mount(attrs({ connections: [connection], onListOneDriveDrives, onSave }));
    await flush();
    m.redraw.sync();

    button('Drive…').click();
    await flush();
    m.redraw.sync();
    expect(onListOneDriveDrives).toHaveBeenCalledWith(connection.id);

    button('✓ My files').click();
    expect(onSave).not.toHaveBeenCalled();

    button('Drive…').click();
    await flush();
    m.redraw.sync();
    button('Team / Documents').click();
    await flush();
    expect(onSave).toHaveBeenCalledWith(
      {
        name: 'Work OneDrive',
        configuration: {
          kind: 'oneDrive',
          email: 'a@example.test',
          drive: { driveId: 'b!lib', label: 'Team / Documents' },
        },
        secret: null,
      },
      connection.id,
    );
  });
});

describe('a server found on the network (task 0541)', () => {
  it('opens a new SFTP connection already filled in with its host and port', async () => {
    mount(
      attrs({
        prefill: { protocol: 'sftp', host: 'nas.local', port: 2222, path: '/', tls: false },
      }),
    );
    await flush();

    const inputs = [...root.querySelectorAll<HTMLInputElement>('input')].map(
      (input) => input.value,
    );
    expect(inputs).toContain('nas.local');
    expect(inputs).toContain('2222');
  });

  it('opens a WebDAV one with its base URL, TLS and advertised path', async () => {
    mount(
      attrs({
        prefill: { protocol: 'webdav', host: 'nas.local', port: 5006, path: '/dav', tls: true },
      }),
    );
    await flush();

    const inputs = [...root.querySelectorAll<HTMLInputElement>('input')].map(
      (input) => input.value,
    );
    expect(inputs).toContain('https://nas.local:5006/dav');
  });

  it('starts on the connection list when nothing was discovered', async () => {
    mount(attrs());
    await flush();
    expect(root.textContent).toContain('Work OneDrive');
  });
});
