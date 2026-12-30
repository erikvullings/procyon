import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import type { McpServerSettings } from '../../models';
import { McpServersEditor, transportSummary } from './mcp-servers-editor';

const stdioServer: McpServerSettings = {
  name: 'files',
  transport: { kind: 'stdio', command: 'npx', args: ['-y', 'files-server'], env: [] },
  enabled: false,
  trusted: false,
  callTimeoutSeconds: 60,
};

let root: HTMLDivElement;

beforeEach(() => {
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

function render(
  client: MockFileManagerClient,
  servers: readonly McpServerSettings[],
  onChange: (servers: readonly McpServerSettings[]) => void,
  onThresholdChange: (threshold: number) => void = () => undefined,
): void {
  // Like the settings editor, the parent keeps the list and redraws with what the editor reports.
  let shown = servers;
  let threshold = 40;
  m.mount(root, {
    view: () =>
      m(McpServersEditor, {
        client,
        servers: shown,
        toolSearchThreshold: threshold,
        onToolSearchThresholdChange: (next) => {
          threshold = next;
          onThresholdChange(next);
        },
        onChange: (next) => {
          shown = next;
          onChange(next);
        },
      }),
  });
  m.redraw.sync();
}

/** Types into the `index`-th field matching `selector`. */
function type(selector: string, value: string, index = 0): void {
  const input = root.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>(selector)[index];
  if (input === undefined) throw new Error(`no ${selector} at ${index}`);
  input.value = value;
  input.dispatchEvent(new Event('input', { bubbles: true }));
  m.redraw.sync();
}

function button(label: string): HTMLElement {
  const found = [...root.querySelectorAll<HTMLElement>('button, a')].find(
    (element) => element.textContent?.trim() === label,
  );
  if (found === undefined) throw new Error(`no button ${label}`);
  return found;
}

describe('McpServersEditor', () => {
  it('lists a server with how it is reached, never a secret', () => {
    render(new MockFileManagerClient(), [stdioServer], vi.fn());
    expect(root.textContent).toContain('files');
    expect(root.textContent).toContain('npx -y files-server');
    expect(
      transportSummary({
        ...stdioServer,
        transport: { kind: 'http', url: 'https://x/mcp', headers: [] },
      }),
    ).toBe('https://x/mcp');
  });

  it('adds a server that is off and untrusted, keeping its secret in the credential store', async () => {
    const client = new MockFileManagerClient();
    const store = vi.spyOn(client, 'storeMcpSecret').mockResolvedValue('ref-1');
    const changes: (readonly McpServerSettings[])[] = [];
    render(client, [], (servers) => changes.push(servers));
    type('input[type=text]', 'notes');
    // With the program type chosen, the second text field is the command.
    type('input[type=text]', 'my-server', 1);
    button('Add environment value').click();
    m.redraw.sync();
    type('.fm-mcp-secret input', 'API_KEY', 0);
    type('.fm-mcp-secret input', 'hunter2', 1);

    button('Add server').click();
    await vi.waitFor(() => expect(changes).toHaveLength(1));
    expect(store).toHaveBeenCalledWith('MCP notes: API_KEY', 'hunter2');
    expect(changes[0]).toEqual([
      {
        name: 'notes',
        transport: {
          kind: 'stdio',
          command: 'my-server',
          args: [],
          env: [{ name: 'API_KEY', secret: 'ref-1' }],
        },
        enabled: false,
        trusted: false,
        callTimeoutSeconds: 60,
      },
    ]);
    // The secret value is in no setting.
    expect(JSON.stringify(changes[0])).not.toContain('hunter2');
  });

  it('refuses a name that is invalid or already used, and nothing is stored', async () => {
    const client = new MockFileManagerClient();
    const store = vi.spyOn(client, 'storeMcpSecret');
    const onChange = vi.fn();
    render(client, [stdioServer], onChange);
    type('input[type=text]', 'FILES');
    button('Add server').click();
    await vi.waitFor(() => expect(root.querySelector('.fm-mcp-error')).not.toBeNull());
    expect(onChange).not.toHaveBeenCalled();
    expect(store).not.toHaveBeenCalled();
  });

  it('removes a server', () => {
    const onChange = vi.fn();
    render(new MockFileManagerClient(), [stdioServer], onChange);
    button('Remove').click();
    expect(onChange).toHaveBeenCalledWith([]);
  });

  it('keeps the timeout of a new server in the accepted range', async () => {
    const client = new MockFileManagerClient();
    const changes: (readonly McpServerSettings[])[] = [];
    render(client, [], (servers) => changes.push(servers));
    type('input[type=text]', 'slow');
    type('input[type=text]', 'my-server', 1);
    type('input[type=number]', '99999');
    button('Add server').click();
    await vi.waitFor(() => expect(changes).toHaveLength(1));
    expect(changes[0]?.[0]?.callTimeoutSeconds).toBe(1800);
  });

  it('changes the timeout of a listed server', () => {
    const onChange = vi.fn();
    render(new MockFileManagerClient(), [stdioServer], onChange);
    const input = root.querySelector<HTMLInputElement>('.fm-mcp-timeout input');
    if (input === null) throw new Error('no timeout field');
    input.value = '120';
    input.dispatchEvent(new Event('change', { bubbles: true }));
    expect(onChange).toHaveBeenCalledWith([{ ...stdioServer, callTimeoutSeconds: 120 }]);
    input.value = '1';
    input.dispatchEvent(new Event('change', { bubbles: true }));
    expect(onChange).toHaveBeenLastCalledWith([{ ...stdioServer, callTimeoutSeconds: 5 }]);
  });

  it('leaves nothing behind when a later secret cannot be stored', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'storeMcpSecret')
      .mockResolvedValueOnce('ref-1')
      .mockRejectedValueOnce(new Error('keychain locked'));
    const discard = vi.spyOn(client, 'discardMcpSecret').mockResolvedValue(true);
    const stored: string[] = [];
    const onChange = vi.fn();
    m.mount(root, {
      view: () =>
        m(McpServersEditor, {
          client,
          servers: [],
          onChange,
          onSecretStored: (secret) => stored.push(secret),
          toolSearchThreshold: 40,
          onToolSearchThresholdChange: () => undefined,
        }),
    });
    m.redraw.sync();
    type('input[type=text]', 'notes');
    type('input[type=text]', 'my-server', 1);
    for (let row = 0; row < 2; row += 1) {
      button('Add environment value').click();
      m.redraw.sync();
      type('.fm-mcp-secret input', `KEY_${row}`, row * 2);
      type('.fm-mcp-secret input', 'value', row * 2 + 1);
    }
    button('Add server').click();
    await vi.waitFor(() => expect(root.querySelector('.fm-mcp-error')).not.toBeNull());
    expect(onChange).not.toHaveBeenCalled();
    expect(stored).toEqual(['ref-1']);
    expect(discard).toHaveBeenCalledWith('ref-1');
  });

  it('discards the secrets of a server when it is removed', () => {
    const client = new MockFileManagerClient();
    const discard = vi.spyOn(client, 'discardMcpSecret').mockResolvedValue(false);
    const server: McpServerSettings = {
      ...stdioServer,
      transport: {
        kind: 'stdio',
        command: 'npx',
        args: [],
        env: [{ name: 'API_KEY', secret: 'ref-3' }],
      },
    };
    render(client, [server], vi.fn());
    button('Remove').click();
    // The backend decides: a secret a saved server uses is kept until the removal is saved.
    expect(discard).toHaveBeenCalledWith('ref-3');
  });

  it('edits the number of tools above which they are searched, within its limits', () => {
    const changed = vi.fn();
    render(new MockFileManagerClient(), [], vi.fn(), changed);
    const input = root.querySelector<HTMLInputElement>('.fm-mcp-tool-search input');
    if (input === null) throw new Error('no threshold field');
    expect(input.value).toBe('40');
    for (const [typed, kept] of [
      ['12', 12],
      ['0', 0],
      ['-3', 0],
      ['5000', 1000],
      ['', 40],
    ] as const) {
      input.value = typed;
      input.dispatchEvent(new Event('change', { bubbles: true }));
      m.redraw.sync();
      expect(changed).toHaveBeenLastCalledWith(kept);
      expect(input.value).toBe(String(kept));
    }
  });
});
