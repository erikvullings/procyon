import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import { createFacesController } from './faces-controller';
import { FacesManagement } from './faces-view';

const roots: HTMLElement[] = [];
afterEach(() => {
  for (const root of roots) {
    m.mount(root, null);
    root.remove();
  }
  roots.length = 0;
  vi.restoreAllMocks();
});

function mount(vnode: () => m.Children): HTMLElement {
  const root = document.createElement('div');
  document.body.appendChild(root);
  roots.push(root);
  m.mount(root, { view: vnode });
  m.redraw.sync();
  return root;
}

async function settle(): Promise<void> {
  for (let i = 0; i < 6; i += 1) await new Promise((resolve) => setTimeout(resolve, 0));
  m.redraw.sync();
}

function click(root: HTMLElement, selector: string): void {
  const element = root.querySelector<HTMLElement>(selector);
  if (element === null) throw new Error(`missing ${selector}`);
  element.click();
}

function newClient(): MockFileManagerClient {
  return new MockFileManagerClient({ latencyMs: 0 });
}

/** A client whose faces are already on, so the People screen shows straight away. */
async function readyClient(): Promise<MockFileManagerClient> {
  const client = newClient();
  await client.enableFaces({ pack: 'default' });
  await client.installFaces();
  return client;
}

describe('faces opt-in', () => {
  it('explains the biometric data and turns the default pack on and installs it', async () => {
    const client = newClient();
    const enable = vi.spyOn(client, 'enableFaces');
    const install = vi.spyOn(client, 'installFaces');
    const root = mount(() => m(FacesManagement, { client }));
    await settle();
    expect(root.querySelector('.fm-faces__intro')?.textContent).toContain('biometric');
    expect(root.querySelector('.fm-faces__licence')).toBeNull();
    click(root, '.fm-faces__turn-on');
    await settle();
    expect(enable).toHaveBeenCalledWith({ pack: 'default' });
    expect(install).toHaveBeenCalledOnce();
    expect(root.querySelector('.fm-people')).not.toBeNull();
    expect(root.querySelector('.fm-faces__optin')).toBeNull();
  });

  it('blocks the non-commercial pack until the licence is accepted', async () => {
    const client = newClient();
    const original = client.getFacesComponent.bind(client);
    vi.spyOn(client, 'getFacesComponent').mockImplementation(async (signal) => {
      const status = await original(signal);
      return {
        ...status,
        packs: status.packs.map((pack) =>
          pack.requiresLicenceAcceptance
            ? {
                ...pack,
                files: [
                  {
                    name: 'buffalo_l',
                    role: 'detector',
                    approximateBytes: 280_000_000,
                    licence: {
                      identifier: 'InsightFace non-commercial',
                      nonCommercial: true,
                      revision: 'r1',
                      url: 'https://example.test/licence',
                      verified: false,
                    },
                  },
                ],
              }
            : pack,
        ),
      };
    });
    const enable = vi.spyOn(client, 'enableFaces');
    const root = mount(() => m(FacesManagement, { client }));
    await settle();
    root
      .querySelector<HTMLInputElement>('input[value="higherAccuracy"]')
      ?.dispatchEvent(new Event('change'));
    await settle();
    expect(root.querySelector('a[href="https://example.test/licence"]')).not.toBeNull();
    const turnOn = root.querySelector<HTMLButtonElement>('.fm-faces__turn-on');
    expect(turnOn?.disabled).toBe(true);
    click(root, '.fm-faces__licence-accept');
    await settle();
    expect(root.querySelector<HTMLButtonElement>('.fm-faces__turn-on')?.disabled).toBe(false);
    click(root, '.fm-faces__turn-on');
    await settle();
    expect(enable).toHaveBeenCalledWith({ pack: 'higherAccuracy', acceptLicence: true });
  });

  it('says the models are not yet available when they cannot be pinned', async () => {
    const client = newClient();
    const original = client.getFacesComponent.bind(client);
    vi.spyOn(client, 'getFacesComponent').mockImplementation(async (signal) => {
      const status = await original(signal);
      return { ...status, packs: status.packs.map((pack) => ({ ...pack, installable: false })) };
    });
    const root = mount(() => m(FacesManagement, { client }));
    await settle();
    expect(root.querySelector('.fm-faces__not-pinned')?.textContent).toContain(
      'cannot be downloaded',
    );
    expect(root.querySelector<HTMLButtonElement>('.fm-faces__turn-on')?.disabled).toBe(true);
  });

  it('turns a server-side NotPinned refusal into the same message', async () => {
    const client = newClient();
    vi.spyOn(client, 'installFaces').mockRejectedValue(
      new Error('model yunet.onnx has no pinned checksum and cannot be installed'),
    );
    const root = mount(() => m(FacesManagement, { client }));
    await settle();
    click(root, '.fm-faces__turn-on');
    await settle();
    expect(root.querySelector('.fm-faces__error')?.textContent).toContain('cannot be downloaded');
  });
});

describe('people screen', () => {
  let created: string[];
  let revoked: string[];
  beforeEach(() => {
    created = [];
    revoked = [];
    URL.createObjectURL = vi.fn(() => {
      const url = `blob:face-${created.length}`;
      created.push(url);
      return url;
    });
    URL.revokeObjectURL = vi.fn((url: string) => {
      revoked.push(url);
    });
  });

  async function mountPeople() {
    const client = await readyClient();
    vi.spyOn(client, 'getFaceCrop').mockResolvedValue(new Uint8Array([0xff, 0xd8, 0xff]));
    const root = mount(() => m(FacesManagement, { client }));
    await settle();
    return { client, root };
  }

  it('lists clusters with crops, counts and the unnamed state, and revokes crop URLs on removal', async () => {
    const { root } = await mountPeople();
    expect(root.querySelectorAll('.fm-people__row')).toHaveLength(2);
    // Crops load after the cluster list renders; wait for them rather than a fixed number of ticks.
    await vi.waitFor(() => {
      m.redraw.sync();
      expect(root.querySelectorAll('.fm-people__row img.fm-people__crop').length).toBeGreaterThan(
        0,
      );
    });
    expect(root.querySelector('.fm-people__row')?.textContent).toContain('5 faces');
    expect(root.querySelector('.fm-people__name.is-unnamed')?.textContent).toBe('Unnamed');
    expect(created.length).toBeGreaterThan(0);
    expect(revoked).toHaveLength(0);
    m.mount(roots[0] as HTMLElement, null);
    expect([...revoked].sort()).toEqual([...created].sort());
  });

  it('only suggests a name; naming needs a click', async () => {
    const { client, root } = await mountPeople();
    const name = vi.spyOn(client, 'nameFaceCluster');
    expect(root.querySelector('.fm-people__suggestion')?.textContent).toContain('Anna');
    expect(name).not.toHaveBeenCalled();
    click(root, '.fm-people__use-suggestion');
    await settle();
    expect(name).toHaveBeenCalledWith(1, 'Anna');
    expect(root.querySelector('.fm-people__suggestion')).toBeNull();
    expect(root.querySelector('.fm-people__row')?.textContent).toContain('Anna');
  });

  it('names a cluster from the detail view and refreshes', async () => {
    const { client, root } = await mountPeople();
    const name = vi.spyOn(client, 'nameFaceCluster');
    click(root, '.fm-people__open');
    await settle();
    const input = root.querySelector<HTMLInputElement>('.fm-people__name-input');
    if (input === null) throw new Error('no name input');
    input.value = 'Bea';
    input.dispatchEvent(new Event('input'));
    m.redraw.sync();
    click(root, '.fm-people__save-name');
    await settle();
    expect(name).toHaveBeenCalledWith(1, 'Bea');
    expect(root.querySelector('.fm-people__detail h5')?.textContent).toBe('Bea');
  });

  it('merges the selected clusters into the first one selected', async () => {
    const { client, root } = await mountPeople();
    const merge = vi.spyOn(client, 'mergeFaceClusters');
    expect(root.querySelector<HTMLButtonElement>('.fm-people__merge')?.disabled).toBe(true);
    const boxes = root.querySelectorAll<HTMLElement>('.fm-people__row [role="checkbox"]');
    boxes[1]?.click();
    m.redraw.sync();
    boxes[0]?.click();
    m.redraw.sync();
    click(root, '.fm-people__merge');
    await settle();
    expect(merge).toHaveBeenCalledWith(2, [1]);
    expect(root.querySelectorAll('.fm-people__row')).toHaveLength(1);
  });

  it('splits selected faces off a cluster', async () => {
    const { client, root } = await mountPeople();
    const split = vi.spyOn(client, 'splitFaceCluster');
    click(root, '.fm-people__open');
    await settle();
    expect(root.querySelector<HTMLButtonElement>('.fm-people__split')?.disabled).toBe(true);
    root.querySelector<HTMLElement>('.fm-people__face [role="checkbox"]')?.click();
    m.redraw.sync();
    click(root, '.fm-people__split');
    await settle();
    expect(split).toHaveBeenCalledWith(1, ['mock-1-f0']);
    click(root, '.fm-people__back');
    m.redraw.sync();
    expect(root.querySelectorAll('.fm-people__row')).toHaveLength(3);
  });

  it('rejects selected faces and whole clusters', async () => {
    const { client, root } = await mountPeople();
    const reject = vi.spyOn(client, 'rejectFaces');
    click(root, '.fm-people__open');
    await settle();
    root.querySelector<HTMLElement>('.fm-people__face [role="checkbox"]')?.click();
    m.redraw.sync();
    click(root, '.fm-people__reject-faces');
    await settle();
    expect(reject).toHaveBeenCalledWith({ faceIds: ['mock-1-f0'] });
    expect(root.querySelector('.fm-faces__notice')).not.toBeNull();
    click(root, '.fm-people__reject-cluster');
    await settle();
    expect(reject).toHaveBeenLastCalledWith({ clusterId: 1 });
    expect(root.querySelector('.fm-people__detail')).toBeNull();
  });

  it('asks for confirmation before deleting all face data', async () => {
    const { client, root } = await mountPeople();
    const remove = vi.spyOn(client, 'removeFacesComponent');
    click(root, '.fm-faces__remove');
    m.redraw.sync();
    expect(root.querySelector('.fm-faces__confirm')?.textContent).toContain('cannot be undone');
    click(root, '.fm-faces__cancel-remove');
    m.redraw.sync();
    expect(remove).not.toHaveBeenCalled();
    click(root, '.fm-faces__remove');
    m.redraw.sync();
    click(root, '.fm-faces__confirm-remove');
    await settle();
    expect(remove).toHaveBeenCalledOnce();
    expect(root.querySelector('.fm-people')).toBeNull();
    expect(root.querySelector('.fm-faces__optin')).not.toBeNull();
    expect(root.querySelector('.fm-faces__notice')?.textContent).toContain('removed');
  });

  it('virtualises a long cluster list', async () => {
    const client = await readyClient();
    const clusters = Array.from({ length: 1000 }, (_, index) => ({
      id: index + 1,
      name: null,
      suggestedName: null,
      faceCount: 2,
      photoCount: 2,
      sampleFaceIds: [`f-${index}`],
    }));
    vi.spyOn(client, 'listFaceClusters').mockResolvedValue({ clusters, total: 1000 });
    const root = mount(() => m(FacesManagement, { client }));
    await settle();
    expect(root.querySelectorAll('.fm-people__row').length).toBeLessThan(30);
  });
});

describe('faces controller', () => {
  it('does not merge fewer than two clusters', async () => {
    const client = await readyClient();
    const merge = vi.spyOn(client, 'mergeFaceClusters');
    const controller = createFacesController(client, () => undefined);
    await controller.refresh();
    controller.toggleCluster(1);
    await controller.merge();
    expect(merge).not.toHaveBeenCalled();
  });
});
