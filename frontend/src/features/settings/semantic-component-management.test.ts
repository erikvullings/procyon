import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { MockClientError, MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import { isTicked } from '../../components/tick-box.test-support';
import { setLocale } from '../../i18n';
import type { EntrySummary, SemanticModelProfile } from '../../models';
import { SemanticComponentManagement } from './semantic-component-management';

let root: HTMLElement;

beforeEach(() => {
  setLocale('en');
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  vi.unstubAllEnvs();
  setLocale('en');
  m.mount(root, null);
  root.remove();
});

function mountComponent(client: MockFileManagerClient): void {
  m.mount(root, { view: () => m(SemanticComponentManagement, { client }) });
  m.redraw.sync();
}

async function waitForLoaded(): Promise<void> {
  await vi.waitFor(() => expect(root.querySelector('.fm-semantic-loading')).toBeNull());
  m.redraw.sync();
}

function button(label: string): HTMLButtonElement {
  const match = [...root.querySelectorAll<HTMLButtonElement>('button')].find(
    (candidate) => candidate.textContent?.trim() === label,
  );
  if (match === undefined) throw new Error(`No button labelled "${label}"`);
  return match;
}

function chooseGemma(): void {
  root
    .querySelector<HTMLInputElement>('.fm-semantic-install input[value="embeddingGemma2"]')
    ?.click();
  m.redraw.sync();
}

function profileCopy(): string {
  return [...root.querySelectorAll('.fm-semantic-profile-copy')]
    .map((item) => item.textContent)
    .join('\n');
}

function setInput(selector: string, value: string): void {
  const input = root.querySelector<HTMLInputElement>(selector);
  if (input === null) throw new Error(`No input matching "${selector}"`);
  input.value = value;
  input.dispatchEvent(new Event('input', { bubbles: true }));
  input.dispatchEvent(new Event('change', { bubbles: true }));
  m.redraw.sync();
}

async function withGemmaProfile(client: MockFileManagerClient): Promise<void> {
  const profiles = await client.listSemanticComponentProfiles();
  const base = profiles[0];
  if (base === undefined) throw new Error('mock catalog has no model profiles');
  const gemma: SemanticModelProfile = {
    ...base,
    profile: 'embeddingGemma2',
    recommended: false,
    resolvedModel: {
      modelId: 'google-embeddinggemma-2',
      revision: '914f7f89142e33e77833254d9c9b90c3cef7303b',
    },
  };
  vi.spyOn(client, 'listSemanticComponentProfiles').mockResolvedValue([...profiles, gemma]);
}

describe('SemanticComponentManagement', () => {
  it('browses local folders while keeping the semantic data destination editable', async () => {
    const client = new MockFileManagerClient();
    const documents: EntrySummary = {
      id: 'documents',
      location: { providerId: 'file', uri: 'file:///Documents' },
      name: 'Documents',
      kind: 'directory',
      hidden: false,
      readOnly: false,
      metadataRevision: 1,
    };
    vi.spyOn(client, 'getVolumes').mockResolvedValue([
      { name: 'Macintosh HD', location: { providerId: 'file', uri: 'file:///' } },
    ]);
    vi.spyOn(client, 'listDirectoryChildren').mockImplementation(async (location) =>
      location.uri === 'file:///' ? [documents] : [],
    );
    mountComponent(client);
    await waitForLoaded();
    root.querySelector<HTMLDetailsElement>('.fm-semantic-move-details')?.setAttribute('open', '');

    const destination = root.querySelector<HTMLInputElement>('#fm-semantic-move-destination');
    expect(destination).not.toBeNull();
    expect(destination?.type).toBe('text');
    button('Browse…').click();
    await vi.waitFor(() => expect(root.querySelector('.fm-tree-row')).not.toBeNull());
    const documentsRow = [...root.querySelectorAll<HTMLElement>('.fm-tree-row')].find((row) =>
      row.textContent?.includes('Documents'),
    );
    documentsRow?.click();
    m.redraw.sync();

    expect(destination?.value).toBe('/Documents');
    expect(root.querySelector('.fm-semantic-move-picker')).toBeNull();
    expect(client.listDirectoryChildren).toHaveBeenCalledWith(
      { providerId: 'file', uri: 'file:///' },
      false,
    );
  });

  it('offers Gemma choices directly and hides artifact files behind optional details', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    await withGemmaProfile(client);
    const createOffer = vi.spyOn(client, 'createSemanticComponentInstallationOffer');
    mountComponent(client);
    await waitForLoaded();
    expect(createOffer).not.toHaveBeenCalled();
    chooseGemma();

    await vi.waitFor(() =>
      expect(createOffer).toHaveBeenCalledWith({ profile: 'embeddingGemma2' }),
    );
    await vi.waitFor(() => expect(root.querySelector('.fm-semantic-gemma-setup')).not.toBeNull());
    expect(root.querySelector('#fm-semantic-gemma-dimensions')).not.toBeNull();
    expect(button('Accept and install').disabled).toBe(true);
    expect(
      [...root.querySelectorAll('button')].some(
        (item) => item.textContent?.trim() === 'Review installation',
      ),
    ).toBe(false);
    const details = root.querySelector<HTMLDetailsElement>('.fm-semantic-offer-details');
    expect(details?.open).toBe(false);
    expect(details?.querySelectorAll('.fm-semantic-offer-component')).toHaveLength(3);
    expect(root.querySelector('.fm-semantic-offer')?.textContent).toContain('Total download');
  });

  it('shows the non-experimental Gemma label only in an approved release build', async () => {
    vi.stubEnv('VITE_GEMMA_QUALIFIED', 'true');
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    await withGemmaProfile(client);
    mountComponent(client);
    await waitForLoaded();

    expect(profileCopy()).toContain('EmbeddingGemma 2');
    expect(profileCopy()).not.toContain('experimental');
  });

  it('describes opt-in Gemma as unqualified in Settings', async () => {
    vi.stubEnv('VITE_GEMMA_OPT_IN', 'true');
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    await withGemmaProfile(client);
    mountComponent(client);
    await waitForLoaded();

    expect(profileCopy()).toContain('EmbeddingGemma 2');
    expect(profileCopy()).toContain('has not completed the full qualification yet');
    expect(profileCopy()).toContain('file an issue for CPU or Windows GPU problems');
  });

  it('gives the Gemma setup and consent focusable, labelled controls', async () => {
    const client = new MockFileManagerClient();
    await withGemmaProfile(client);
    mountComponent(client);
    await waitForLoaded();
    root
      .querySelector<HTMLInputElement>('.fm-semantic-install input[value="embeddingGemma2"]')
      ?.click();
    await vi.waitFor(() => expect(root.querySelector('.fm-semantic-gemma-setup')).not.toBeNull());

    const controls = [
      '#fm-semantic-gemma-dimensions',
      '#fm-semantic-gemma-images',
      '#fm-semantic-gemma-audio',
      '#fm-semantic-gemma-video',
      '.fm-semantic-gemma-setup .fm-semantic-confirmation:last-child [role="checkbox"]',
    ];
    for (const selector of controls) {
      const input = root.querySelector<HTMLInputElement | HTMLSelectElement>(selector);
      expect(input, selector).not.toBeNull();
      expect(
        input?.labels?.[0]?.textContent?.trim() ?? input?.getAttribute('aria-label'),
        selector,
      ).toBeTruthy();
      input?.focus();
      expect(document.activeElement, selector).toBe(input);
    }
    expect(button('Accept and install').disabled).toBe(true);
  });

  it('requires immutable Gemma choices and fresh-index consent before installing beside E5', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    await withGemmaProfile(client);
    vi.spyOn(client, 'getSemanticComponentCapabilities').mockResolvedValue({
      authority: 'desktopManaged',
      runtimeExecutableDownload: 'directDistribution',
      operations: ['viewStatus', 'viewCatalog', 'createInstallationOffer', 'installOrEnable'],
    });
    const initialize = vi.spyOn(client, 'initializeGemmaLibrary').mockResolvedValue();
    const accept = vi.spyOn(client, 'acceptSemanticComponentInstallationOffer');
    mountComponent(client);
    await waitForLoaded();

    const selectable = root.querySelectorAll<HTMLInputElement>(
      '.fm-semantic-install input[type="radio"]',
    );
    expect([...selectable].map((option) => option.value)).toContain('embeddingGemma2');
    expect(selectable.length).toBeGreaterThan(1);
    chooseGemma();
    await vi.waitFor(() => expect(root.querySelector('.fm-semantic-gemma-setup')).not.toBeNull());
    expect(button('Accept and install').disabled).toBe(true);
    const dimensions = root.querySelector<HTMLSelectElement>('#fm-semantic-gemma-dimensions');
    if (dimensions === null) throw new Error('Gemma dimensions missing');
    expect(dimensions.classList).toContain('browser-default');
    expect(root.textContent).toContain(
      'Saving Settings does not install Gemma. Accept and install creates the new library and starts the model download.',
    );
    dimensions.value = '256';
    dimensions.dispatchEvent(new Event('change', { bubbles: true }));
    root.querySelector<HTMLInputElement>('#fm-semantic-gemma-images')?.click();
    root.querySelector<HTMLInputElement>('#fm-semantic-gemma-video')?.click();
    const consent = [
      ...root.querySelectorAll<HTMLInputElement>('.fm-semantic-gemma-setup [role="checkbox"]'),
    ].at(-1);
    consent?.click();
    m.redraw.sync();
    expect(button('Accept and install').disabled).toBe(false);

    button('Accept and install').click();
    await vi.waitFor(() => expect(accept).toHaveBeenCalledOnce());
    expect(initialize).toHaveBeenCalledWith({
      dimensions: 256,
      images: true,
      audio: false,
      video: true,
      confirmFreshIndex: true,
    });
  });

  it('announces Gemma installation immediately while the model download is pending', async () => {
    const client = new MockFileManagerClient();
    await withGemmaProfile(client);
    vi.spyOn(client, 'initializeGemmaLibrary').mockResolvedValue();
    const accept = client.acceptSemanticComponentInstallationOffer.bind(client);
    let finishInstall: (() => void) | undefined;
    vi.spyOn(client, 'acceptSemanticComponentInstallationOffer').mockImplementation(
      async (request) => {
        await new Promise<void>((resolve) => {
          finishInstall = resolve;
        });
        return accept(request);
      },
    );
    mountComponent(client);
    await waitForLoaded();
    root
      .querySelector<HTMLInputElement>('.fm-semantic-install input[value="embeddingGemma2"]')
      ?.click();
    await vi.waitFor(() => expect(root.querySelector('.fm-semantic-gemma-setup')).not.toBeNull());
    const dimensions = root.querySelector<HTMLSelectElement>('#fm-semantic-gemma-dimensions');
    if (dimensions === null) throw new Error('Gemma dimensions missing');
    dimensions.value = '256';
    dimensions.dispatchEvent(new Event('change', { bubbles: true }));
    const consent = [
      ...root.querySelectorAll<HTMLInputElement>('.fm-semantic-gemma-setup [role="checkbox"]'),
    ].at(-1);
    consent?.click();
    m.redraw.sync();
    button('Accept and install').click();
    m.redraw.sync();

    expect(root.querySelector('.fm-semantic-offer [role="status"]')?.textContent).toContain(
      'Starting the signed model download',
    );
    const installing = button('Installing…');
    expect(installing.disabled).toBe(true);
    expect(installing.getAttribute('aria-busy')).toBe('true');
    expect(installing.classList.contains('fm-busy-button')).toBe(true);
    await vi.waitFor(() => expect(finishInstall).toBeTypeOf('function'));
    finishInstall?.();
    await vi.waitFor(() => expect(root.textContent).toContain('Installed and enabled'));
    expect(root.querySelector('[aria-busy="true"].fm-busy-button')).toBeNull();
    expect(root.querySelector('.fm-semantic-offer [role="status"]')).toBeNull();
  });

  it('shows persisted Gemma choices as locked when retrying an installation', async () => {
    const client = new MockFileManagerClient();
    await withGemmaProfile(client);
    vi.spyOn(client, 'getGemmaLibrarySetup').mockResolvedValue({
      dimensions: 512,
      images: false,
      audio: true,
      video: false,
      imageDevice: 'cpu',
      pdfImagePageBudget: 4,
    });
    const initialize = vi.spyOn(client, 'initializeGemmaLibrary');
    mountComponent(client);
    await waitForLoaded();
    const gemma = root.querySelector<HTMLInputElement>(
      '.fm-semantic-install input[value="embeddingGemma2"]',
    );
    gemma?.click();
    await vi.waitFor(() => expect(root.textContent).toContain('Existing library: 512 dimensions'));
    expect(root.querySelector('#fm-semantic-gemma-dimensions')).toBeNull();
    expect(button('Accept and install').disabled).toBe(false);
    button('Accept and install').click();
    await vi.waitFor(() => expect(root.textContent).toContain('Installed and enabled'));
    expect(initialize).not.toHaveBeenCalled();
  });

  it('shows meaningful loading copy, then loads capabilities, status, and profiles', async () => {
    const client = new MockFileManagerClient();
    const capabilities = vi.spyOn(client, 'getSemanticComponentCapabilities');
    const status = vi.spyOn(client, 'getSemanticComponentStatus');
    const profiles = vi.spyOn(client, 'listSemanticComponentProfiles');

    mountComponent(client);

    expect(root.querySelector('.fm-semantic-loading')?.textContent).toContain(
      'Loading semantic component status',
    );
    await waitForLoaded();
    expect(capabilities).toHaveBeenCalledOnce();
    expect(status).toHaveBeenCalledOnce();
    expect(profiles).toHaveBeenCalledOnce();
    expect(root.textContent).toContain('Not installed');
  });

  it('labels an installed developer catalog as non-production', async () => {
    const client = new MockFileManagerClient();
    await withGemmaProfile(client);
    const profiles = await client.listSemanticComponentProfiles();
    vi.spyOn(client, 'getSemanticComponentCapabilities').mockResolvedValue({
      authority: 'desktopManaged',
      runtimeExecutableDownload: 'directDistribution',
      operations: ['viewStatus', 'viewCatalog', 'createInstallationOffer', 'installOrEnable'],
    });
    vi.spyOn(client, 'listSemanticComponentProfiles').mockResolvedValue(
      profiles.map((profile) => ({
        ...profile,
        resolvedModel: {
          ...profile.resolvedModel,
          modelId:
            profile.profile === 'embeddingGemma2'
              ? profile.resolvedModel.modelId
              : 'procyon.dev.hashing-embedding',
        },
      })),
    );

    mountComponent(client);
    await waitForLoaded();

    expect(root.textContent).toContain('Development-only bundle');
    expect(root.textContent).toContain('deterministic test embedder');
    expect(root.textContent).toContain('must not be used in production');

    root
      .querySelector<HTMLInputElement>('.fm-semantic-install input[value="embeddingGemma2"]')
      ?.click();
    m.redraw.sync();
    expect(root.textContent).not.toContain('Development-only');
    expect(root.textContent).not.toContain('deterministic test embedder');
  });

  it('shows administrator-provisioned status read-only without forbidden controls', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    vi.spyOn(client, 'getSemanticComponentCapabilities').mockResolvedValue({
      authority: 'administratorProvisioned',
      runtimeExecutableDownload: 'administratorProvisioned',
      operations: ['viewStatus', 'viewCatalog'],
    });

    mountComponent(client);
    await waitForLoaded();

    expect(root.textContent).toContain('managed by your administrator');
    expect(root.querySelectorAll('.fm-semantic-action')).toHaveLength(0);
    expect(root.textContent).not.toContain('Pause indexing');
    expect(root.textContent).not.toContain('Uninstall components');
  });

  it('does not request a catalog or expose actions when semantic support is unavailable', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'unavailable' });
    const profiles = vi.spyOn(client, 'listSemanticComponentProfiles');
    mountComponent(client);
    await waitForLoaded();

    expect(root.textContent).toContain('This build cannot install or use');
    expect(profiles).not.toHaveBeenCalled();
    expect(root.querySelectorAll('.fm-semantic-action')).toHaveLength(0);
  });

  it.each([
    ['directDistribution', true],
    ['simulated', true],
    ['prohibitedByMacAppStore', false],
  ] as const)(
    'makes pre-install desktop management actionable for %s distribution',
    async (runtimeExecutableDownload, actionable) => {
      const client = new MockFileManagerClient({ semanticLifecycle: 'absent' });
      vi.spyOn(client, 'getSemanticComponentCapabilities').mockResolvedValue({
        authority: 'desktopManaged',
        runtimeExecutableDownload,
        operations: ['viewStatus', 'viewCatalog', 'createInstallationOffer', 'installOrEnable'],
      });

      mountComponent(client);
      await waitForLoaded();

      expect(root.querySelector('.fm-semantic-install') !== null).toBe(actionable);
      expect(root.querySelectorAll('.fm-semantic-action')).toHaveLength(actionable ? 1 : 0);
      if (actionable) {
        expect(root.querySelector('.fm-semantic-install .fm-semantic-action')?.classList).toContain(
          'btn',
        );
      } else {
        expect(root.textContent).toContain('cannot download executable semantic components');
      }
    },
  );

  it('offers the previously chosen model again when an upgrade removed its components', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    const installed = await client.getSemanticComponentStatus();
    vi.spyOn(client, 'getSemanticComponentStatus').mockResolvedValue({
      ...installed,
      lifecycle: { state: 'absent' },
    });
    const offer = vi.spyOn(client, 'createSemanticComponentInstallationOffer');

    mountComponent(client);
    await waitForLoaded();

    await vi.waitFor(() => expect(root.querySelector('.fm-semantic-offer')).not.toBeNull());
    expect(offer).toHaveBeenCalledTimes(1);
    expect(root.querySelector('.fm-semantic-accept')).not.toBeNull();
  });

  it('shows a load error with a working retry and an empty-profile state', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'getSemanticComponentCapabilities').mockRejectedValueOnce(
      new Error('offline'),
    );
    mountComponent(client);

    await vi.waitFor(() =>
      expect(root.querySelector('[role="alert"]')?.textContent).toContain('offline'),
    );
    expect(root.querySelector('[role="alert"]')?.textContent).toContain(
      'Restore or reinstall the semantic components',
    );
    button('Retry').click();
    await vi.waitFor(() => expect(root.textContent).toContain('Not installed'));

    m.mount(root, null);
    const emptyClient = new MockFileManagerClient();
    vi.spyOn(emptyClient, 'listSemanticComponentProfiles').mockResolvedValue([]);
    mountComponent(emptyClient);
    await waitForLoaded();
    expect(root.textContent).toContain('No model profiles are available');
    expect(button('Review installation').disabled).toBe(true);
  });

  it('requires a reviewed complete disclosure before explicit installation consent', async () => {
    const client = new MockFileManagerClient();
    const createOffer = vi.spyOn(client, 'createSemanticComponentInstallationOffer');
    const acceptOffer = vi.spyOn(client, 'acceptSemanticComponentInstallationOffer');

    mountComponent(client);
    await waitForLoaded();

    const profileOptions = root.querySelectorAll<HTMLInputElement>(
      '.fm-semantic-install .fm-semantic-profile-option input[type="radio"]',
    );
    expect(profileOptions).toHaveLength(3);
    expect(
      root.querySelectorAll(
        '.fm-semantic-install .fm-semantic-radio-option > input[type="radio"] + .fm-semantic-radio-copy',
      ),
    ).toHaveLength(3);
    expect(profileOptions[0]?.checked).toBe(true);
    expect(root.textContent).toContain('Recommended');
    expect(createOffer).not.toHaveBeenCalled();
    expect(acceptOffer).not.toHaveBeenCalled();

    button('Review installation').click();
    await vi.waitFor(() =>
      expect(root.querySelectorAll('.fm-semantic-offer-component')).toHaveLength(3),
    );
    expect(root.textContent).toContain('mock-signed-catalog-revision');
    expect(root.textContent).toContain('mock-compact-multilingual-revision');
    expect(root.textContent).toContain(
      'Embedding inference and semantic index data stay on this device.',
    );
    expect(root.textContent).toContain('mock/semantic');
    expect(root.textContent).toContain('Minimum free-space reserve');
    expect(root.textContent).toContain('Total download');
    expect(root.textContent).toContain('Total installed');
    expect(root.textContent).toContain('Peak RAM');
    expect(root.textContent).toContain('License');
    expect(acceptOffer).not.toHaveBeenCalled();

    button('Accept and install').click();
    await vi.waitFor(() => expect(acceptOffer).toHaveBeenCalledWith({ offerId: 'mock-offer-1' }));
    await vi.waitFor(() => expect(root.textContent).toContain('Installed and enabled'));
  });

  it('renders distinct pause, remove, move, and uninstall controls for installed components', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    const workerPatch = vi.spyOn(client, 'installSemanticComponentWorkerPatch');
    mountComponent(client);
    await waitForLoaded();

    expect(button('Pause indexing').disabled).toBe(false);
    expect(button('Review removal')).toBeInstanceOf(HTMLButtonElement);
    expect(button('Move data')).toBeInstanceOf(HTMLButtonElement);
    expect(button('Confirm uninstall').disabled).toBe(true);
    expect(root.textContent).toContain('Active model');
    expect(root.textContent).toContain('mock-compact-multilingual-revision');
    expect(root.querySelectorAll('.fm-semantic-installed-component')).toHaveLength(3);
    expect(root.textContent).toContain('In use');
    expect(root.querySelectorAll('.fm-semantic-disk-category')).toHaveLength(3);
    expect(root.textContent).toContain(
      'Only storage categories currently using disk space are shown.',
    );
    expect(root.textContent).not.toContain('Separate extracted-content cache');
    expect(root.textContent?.toLowerCase()).not.toContain('worker patch');
    expect(workerPatch).not.toHaveBeenCalled();

    m.mount(root, null);
    mountComponent(new MockFileManagerClient({ semanticLifecycle: 'paused' }));
    await waitForLoaded();
    expect(button('Resume indexing').disabled).toBe(false);
    expect(root.textContent).not.toContain('Pause indexing');
  });

  it('shows only active components until rollback copies are expanded', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    const status = await client.getSemanticComponentStatus();
    const worker = status.components.find((component) => component.kind === 'worker');
    const model = status.components.find((component) => component.kind === 'model');
    if (worker === undefined || model === undefined) {
      throw new Error('mock semantic components are incomplete');
    }
    vi.spyOn(client, 'getSemanticComponentStatus').mockResolvedValue({
      ...status,
      components: [
        ...status.components,
        {
          ...worker,
          artifactId: 'mock-worker-previous',
          version: '0.9.0',
          state: 'rollback',
        },
        {
          ...model,
          artifactId: 'mock-model-previous',
          componentId: 'mock-model-previous',
          version: '0.9.0',
          state: 'rollback',
        },
      ],
    });

    mountComponent(client);
    await waitForLoaded();

    expect(root.querySelectorAll('.fm-semantic-active-components > li')).toHaveLength(3);
    const previous = root.querySelector<HTMLDetailsElement>('.fm-semantic-rollback-components');
    expect(previous?.open).toBe(false);
    expect(previous?.querySelector('summary')?.textContent).toContain(
      '2 previous components retained',
    );
    expect(previous?.querySelectorAll('.fm-semantic-previous-components > li')).toHaveLength(2);
    expect(previous?.textContent).toContain('Rollback copy');
  });

  it('disables actions and reports progress while an action is busy', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    let release: (() => void) | undefined;
    vi.spyOn(client, 'pauseSemanticComponentIndexing').mockImplementation(
      () =>
        new Promise<void>((resolve) => {
          release = resolve;
        }),
    );
    mountComponent(client);
    await waitForLoaded();

    button('Pause indexing').click();
    m.redraw.sync();

    expect(button('Working…').disabled).toBe(true);
    release?.();
    await vi.waitFor(() => expect(root.textContent).toContain('Pause indexing'));
  });

  it('renders low-disk state and action failures as accessible alerts', async () => {
    mountComponent(new MockFileManagerClient({ semanticLifecycle: 'lowDisk' }));
    await waitForLoaded();
    expect(root.querySelector('[role="alert"]')?.textContent).toContain('Not enough free space');

    m.mount(root, null);
    const failure = new MockClientError('indexing', 'Indexer refused to pause');
    mountComponent(
      new MockFileManagerClient({
        semanticLifecycle: 'installedEnabled',
        failures: { pauseSemanticComponentIndexing: failure },
      }),
    );
    await waitForLoaded();
    button('Pause indexing').click();
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-semantic-action-error')?.textContent).toContain(
        'Indexer refused to pause',
      ),
    );
    const actionError = root.querySelector('.fm-semantic-action-error');
    const actions = root.querySelector('.fm-semantic-actions');
    expect(
      actionError !== null &&
        actions !== null &&
        (actionError.compareDocumentPosition(actions) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0,
    ).toBe(true);
  });

  it('shows typed Tauri errors and refreshes consumed offers after a failed install', async () => {
    const client = new MockFileManagerClient();
    const lowDiskStatus = await new MockFileManagerClient({
      semanticLifecycle: 'lowDisk',
    }).getSemanticComponentStatus();
    const getStatus = vi
      .spyOn(client, 'getSemanticComponentStatus')
      .mockResolvedValue(lowDiskStatus);
    vi.spyOn(client, 'acceptSemanticComponentInstallationOffer').mockRejectedValue({
      code: 'insufficientSpace',
      message: 'Free another 2 GiB before installing.',
    });

    mountComponent(client);
    await waitForLoaded();
    button('Review installation').click();
    await vi.waitFor(() => expect(root.textContent).toContain('Installation disclosure'));
    const acceptButton = button('Accept and install');
    expect(acceptButton.classList).toContain('btn');
    acceptButton.click();

    await vi.waitFor(() =>
      expect(root.querySelector('.fm-semantic-action-error')?.textContent).toContain(
        'Free another 2 GiB before installing.',
      ),
    );
    expect(getStatus.mock.calls.length).toBeGreaterThanOrEqual(3);
    expect(root.textContent).toContain('Not enough free space');
    expect(root.querySelector('.fm-semantic-offer')).toBeNull();
  });

  it.each([
    ['unavailable', 'Semantic components unavailable'],
    ['absent', 'Not installed'],
    ['offered', 'Installation offer awaiting review'],
    ['downloading', 'Downloading'],
    ['downloadingResumable', 'Download can resume'],
    ['paused', 'Indexing paused'],
    ['updateFailedRolledBack', 'Update failed; restored version 1.0.0'],
    ['uninstalledRetain', 'Components uninstalled; index retained'],
    ['uninstalledDelete', 'Components and index deleted'],
  ] as const)('renders the %s lifecycle state', async (semanticLifecycle, copy) => {
    mountComponent(new MockFileManagerClient({ semanticLifecycle }));
    await waitForLoaded();

    expect(root.textContent).toContain(copy);
  });

  it('presents a failed upgrade and restored active version as an alert', async () => {
    mountComponent(new MockFileManagerClient({ semanticLifecycle: 'updateFailedRolledBack' }));
    await waitForLoaded();

    const alert = root.querySelector('.fm-semantic-lifecycle[role="alert"]');
    expect(alert?.textContent).toContain('Update failed; restored version 1.0.0');
    expect(alert?.textContent).toContain('Failed version: 1.0.1');
    expect(root.textContent).toContain('Uninstall components');
  });

  it('requires an explicit retain/delete choice before uninstalling', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    const uninstall = vi.spyOn(client, 'uninstallSemanticComponents');
    mountComponent(client);
    await waitForLoaded();

    expect(button('Confirm uninstall').disabled).toBe(true);
    expect(root.textContent).toContain('Retain index');
    expect(root.textContent).toContain('Delete index');
    expect(root.querySelectorAll('.fm-semantic-uninstall-option')).toHaveLength(2);
    expect(root.querySelectorAll('.fm-semantic-uninstall-copy')).toHaveLength(2);
    expect(
      root.querySelectorAll(
        '.fm-semantic-uninstall-options .fm-semantic-radio-option > input[type="radio"] + .fm-semantic-radio-copy',
      ),
    ).toHaveLength(2);
    root.querySelector<HTMLInputElement>('#fm-semantic-uninstall-delete')?.click();
    m.redraw.sync();
    button('Confirm uninstall').click();

    await vi.waitFor(() => expect(uninstall).toHaveBeenCalledWith({ indexDecision: 'delete' }));
    await vi.waitFor(() => expect(root.textContent).toContain('Components and index deleted'));
  });

  it('reviews authoritative removal counts before confirming only the opaque plan ID', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    const createPlan = vi.spyOn(client, 'createSemanticComponentIndexRemovalPlan');
    const confirmRemoval = vi.spyOn(client, 'confirmSemanticComponentIndexRemoval');
    mountComponent(client);
    await waitForLoaded();

    const removalDetails = root.querySelector<HTMLDetailsElement>('.fm-semantic-remove-details');
    removalDetails?.setAttribute('open', '');
    setInput('#fm-semantic-enrolment-id', 'library-1');
    expect(removalDetails?.querySelector('input[type="number"]')).toBeNull();
    button('Review removal').click();

    await vi.waitFor(() =>
      expect(createPlan).toHaveBeenCalledWith({
        enrolmentId: 'library-1',
      }),
    );
    await vi.waitFor(() => expect(root.textContent).toContain('Authoritative removal plan'));
    expect(root.textContent).toContain('Conversation evidence records');
    expect(root.querySelector('.fm-semantic-removal-conversation-evidence')?.textContent).toBe('3');
    expect(button('Confirm removal').disabled).toBe(true);

    root.querySelector<HTMLInputElement>('#fm-semantic-remove-confirm')?.click();
    m.redraw.sync();
    button('Confirm removal').click();

    await vi.waitFor(() =>
      expect(confirmRemoval).toHaveBeenCalledWith({
        planId: 'mock-index-removal-1',
      }),
    );
  });

  it('exposes resumable migration controls for a managed desktop runtime', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'migrating' });
    vi.spyOn(client, 'getSemanticComponentCapabilities').mockResolvedValue({
      authority: 'desktopManaged',
      runtimeExecutableDownload: 'directDistribution',
      operations: [
        'viewStatus',
        'viewCatalog',
        'createInstallationOffer',
        'installOrEnable',
        'installWorkerPatch',
        'pauseIndexing',
        'resumeIndexing',
        'removeIndex',
        'moveData',
        'uninstallComponents',
        'importLocalModel',
        'planModelMigration',
        'confirmModelMigration',
        'checkpointModelMigration',
        'completeModelMigration',
      ],
    });

    mountComponent(client);
    await waitForLoaded();

    expect(root.querySelector('#fm-semantic-checkpoint-documents')).not.toBeNull();
    expect(root.querySelector('#fm-semantic-checkpoint-cursor')).not.toBeNull();
    expect(root.textContent).toContain('Save checkpoint');
    expect(root.textContent).toContain('Complete migration');
  });

  it('offers the current signed model when an older model used the same profile name', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    const status = await client.getSemanticComponentStatus();
    const profiles = await client.listSemanticComponentProfiles();
    const compact = profiles.find((profile) => profile.profile === 'compactMultilingual');
    const quality = profiles.find((profile) => profile.profile === 'multilingualQuality');
    if (status.activeModel == null || compact === undefined || quality === undefined) {
      throw new Error('mock semantic profiles are incomplete');
    }
    vi.spyOn(client, 'getSemanticComponentStatus').mockResolvedValue({
      ...status,
      activeModel: {
        profile: 'multilingualQuality',
        identity: compact.resolvedModel,
      },
    });
    const plan = vi.spyOn(client, 'planSemanticComponentModelMigration');

    mountComponent(client);
    await waitForLoaded();

    expect(root.textContent).toContain('This profile still uses an older model package');
    expect(root.textContent).toContain('Update available');
    expect(
      root.querySelector<HTMLInputElement>(
        '.fm-semantic-install input[value="multilingualQuality"]',
      )?.checked,
    ).toBe(true);
    root
      .querySelector<HTMLInputElement>('.fm-semantic-install input[value="multilingualQuality"]')
      ?.click();
    m.redraw.sync();

    await vi.waitFor(() =>
      expect(plan).toHaveBeenCalledWith({
        profile: 'multilingualQuality',
        estimate: { documents: 0, sourceBytes: 0 },
      }),
    );
  });

  it('keeps alternate E5 installation behind a model-change disclosure when Gemma is active', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    await withGemmaProfile(client);
    const status = await client.getSemanticComponentStatus();
    const profiles = await client.listSemanticComponentProfiles();
    const gemma = profiles.find((profile) => profile.profile === 'embeddingGemma2');
    if (gemma === undefined) throw new Error('missing Gemma fixture');
    vi.spyOn(client, 'getSemanticComponentStatus').mockResolvedValue({
      ...status,
      activeModel: { profile: 'embeddingGemma2', identity: gemma.resolvedModel },
    });
    mountComponent(client);
    await waitForLoaded();

    const switcher = root.querySelector<HTMLDetailsElement>('.fm-semantic-model-switch');
    expect(switcher?.open).toBe(false);
    expect(switcher?.querySelector('summary')?.textContent).toContain('Change embedding model');
    expect(switcher?.querySelector('input[value="compactMultilingual"]')).not.toBeNull();
    expect(root.querySelector('.fm-semantic-active-model')?.textContent).toContain(
      'EmbeddingGemma 2',
    );
    expect(root.querySelector<HTMLDetailsElement>('.fm-semantic-status-details')?.open).toBe(false);
  });

  it('renders resumable migration progress and exposes profile plan and confirmation', async () => {
    mountComponent(new MockFileManagerClient({ semanticLifecycle: 'migrating' }));
    await waitForLoaded();

    expect(root.querySelector<HTMLProgressElement>('.fm-semantic-migration-progress')?.value).toBe(
      4,
    );
    expect(root.textContent).toContain('4 of 10 documents');
    expect(root.textContent).toContain('mock-resume-cursor');

    m.mount(root, null);
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    const plan = vi.spyOn(client, 'planSemanticComponentModelMigration');
    const confirm = vi.spyOn(client, 'confirmSemanticComponentModelMigration');
    const checkpoint = vi.spyOn(client, 'checkpointSemanticComponentModelMigration');
    const complete = vi.spyOn(client, 'completeSemanticComponentModelMigration');
    mountComponent(client);
    await waitForLoaded();
    expect(root.querySelector('#fm-semantic-migration-documents')).toBeNull();
    expect(root.querySelector('#fm-semantic-migration-source-bytes')).toBeNull();
    expect(root.querySelector('#fm-semantic-migration-profile')).toBeNull();
    root
      .querySelector<HTMLInputElement>('.fm-semantic-install input[value="multilingualQuality"]')
      ?.click();
    m.redraw.sync();
    await vi.waitFor(() =>
      expect(plan).toHaveBeenCalledWith({
        profile: 'multilingualQuality',
        estimate: { documents: 0, sourceBytes: 0 },
      }),
    );
    await vi.waitFor(() => expect(root.textContent).toContain('Full reindex required'));
    button('Confirm migration').click();

    await vi.waitFor(() => expect(confirm).toHaveBeenCalledOnce());
    await vi.waitFor(() =>
      expect(checkpoint).toHaveBeenCalledWith({
        migrationId: expect.any(String),
        completedDocuments: 0,
        resumeCursor: null,
      }),
    );
    await vi.waitFor(() => expect(complete).toHaveBeenCalledOnce());
    await vi.waitFor(() => expect(root.textContent).toContain('Multilingual quality'));
  });

  it('shows a failed migration confirmation directly below its confirmation button', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    vi.spyOn(client, 'confirmSemanticComponentModelMigration').mockRejectedValue(
      new MockClientError(
        'installedArtifactInvalid',
        'artifact `procyon.dev.worker` failed integrity validation',
      ),
    );
    mountComponent(client);
    await waitForLoaded();
    root
      .querySelector<HTMLInputElement>('.fm-semantic-install input[value="multilingualQuality"]')
      ?.click();
    m.redraw.sync();
    await vi.waitFor(() => expect(root.textContent).toContain('Full reindex required'));

    const confirmation = button('Confirm migration');
    confirmation.click();

    await vi.waitFor(() =>
      expect(root.querySelector('.fm-semantic-action-error')?.textContent).toContain(
        'failed integrity validation',
      ),
    );
    expect(root.querySelectorAll('.fm-semantic-action-error')).toHaveLength(1);
    expect(confirmation.nextElementSibling).toBe(root.querySelector('.fm-semantic-action-error'));
  });

  it('collects every required local-model metadata field without offering a URL field', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    const importModel = vi.spyOn(client, 'importSemanticComponentLocalModel');
    mountComponent(client);
    await waitForLoaded();

    expect(root.querySelector('.fm-semantic-local-model-details')).toBeNull();
    const developerTools = root.querySelector<HTMLInputElement>(
      '.fm-semantic-developer-tools-toggle [role="checkbox"]',
    );
    expect(isTicked(developerTools)).toBe(false);
    developerTools?.click();
    m.redraw.sync();
    root
      .querySelector<HTMLDetailsElement>('.fm-semantic-local-model-details')
      ?.setAttribute('open', '');
    const localModelDetails = root.querySelector<HTMLDetailsElement>(
      '.fm-semantic-local-model-details',
    );
    expect(localModelDetails?.querySelector('summary')?.textContent).toContain('Developer tool');
    expect(localModelDetails?.textContent).toContain(
      'This does not switch between the signed models above.',
    );
    const dimensions = localModelDetails?.querySelector<HTMLInputElement>(
      '#fm-semantic-local-dimensions',
    );
    expect(dimensions?.classList.contains('fm-semantic-number-input')).toBe(true);
    const normalization = localModelDetails?.querySelector<HTMLSelectElement>(
      '#fm-semantic-local-normalization',
    );
    expect(normalization?.classList.contains('browser-default')).toBe(true);
    expect(normalization?.value).toBe('unitLength');
    expect(normalization?.selectedOptions[0]?.textContent).toBe('Unit length');
    const values: ReadonlyArray<readonly [string, string]> = [
      ['#fm-semantic-local-source-path', 'https://models.example.test/model'],
      ['#fm-semantic-local-model-id', 'local-model'],
      ['#fm-semantic-local-revision', 'revision-1'],
      ['#fm-semantic-local-license-spdx', 'Apache-2.0'],
      ['#fm-semantic-local-license-notice', 'Local model'],
      ['#fm-semantic-local-tokenizer', 'tokenizer-1'],
      ['#fm-semantic-local-dimensions', '384'],
      ['#fm-semantic-local-runtime-id', 'mock-runtime'],
      ['#fm-semantic-local-runtime-version', '^1'],
      ['#fm-semantic-local-languages', 'en, nl'],
      ['#fm-semantic-local-disk-bytes', '100'],
      ['#fm-semantic-local-ram-bytes', '200'],
      ['#fm-semantic-local-documents', '10'],
      ['#fm-semantic-local-source-bytes', '1000'],
    ];
    for (const [selector, value] of values) setInput(selector, value);
    expect(root.querySelector('input[type="url"]')).toBeNull();
    expect(button('Review local model migration').disabled).toBe(true);
    setInput('#fm-semantic-local-source-path', '/models/local');
    const profile = root.querySelector<HTMLSelectElement>('#fm-semantic-local-profile');
    expect(profile).not.toBeNull();
    expect(localModelDetails?.querySelector('input[type="radio"]')).toBeNull();
    if (profile === null) throw new Error('Developer target profile select is missing');
    profile.value = 'compactEnglish';
    profile.dispatchEvent(new Event('change', { bubbles: true }));
    m.redraw.sync();
    button('Review local model migration').click();

    await vi.waitFor(() => expect(importModel).toHaveBeenCalledOnce());
    expect(importModel).toHaveBeenCalledWith(
      expect.objectContaining({
        sourcePath: '/models/local',
        modelId: 'local-model',
        upstreamRevision: 'revision-1',
        licenseSpdx: 'Apache-2.0',
        licenseNotice: 'Local model',
        tokenizer: 'tokenizer-1',
        dimensions: 384,
        normalization: 'unitLength',
        runtimeComponentId: 'mock-runtime',
        runtimeVersionRequirement: '^1',
        languageCoverage: ['en', 'nl'],
        estimatedDiskBytes: 100,
        estimatedRamBytes: 200,
        profile: 'compactEnglish',
        estimate: { documents: 10, sourceBytes: 1000 },
      }),
    );
  });

  it('does not repeat disclosure titles as inner fieldset legends', async () => {
    const client = new MockFileManagerClient({ semanticLifecycle: 'installedEnabled' });
    mountComponent(client);
    await waitForLoaded();
    root
      .querySelector<HTMLInputElement>('.fm-semantic-developer-tools-toggle [role="checkbox"]')
      ?.click();
    m.redraw.sync();

    for (const selector of [
      '.fm-semantic-remove-details',
      '.fm-semantic-move-details',
      '.fm-semantic-local-model-details',
    ]) {
      const details = root.querySelector<HTMLDetailsElement>(selector);
      expect(details).not.toBeNull();
      const summary = details?.querySelector('summary')?.textContent?.trim();
      const legends = [...(details?.querySelectorAll('legend') ?? [])].map((legend) =>
        legend.textContent?.trim(),
      );
      expect(legends).not.toContain(summary);
    }
  });

  it('uses the Dutch catalogue for all static semantic management copy', async () => {
    setLocale('nl');
    mountComponent(new MockFileManagerClient());
    await waitForLoaded();

    expect(root.querySelector('.fm-semantic-management')?.getAttribute('aria-label')).toBe(
      'Semantische onderdelen',
    );
    expect(root.textContent).toContain('Niet geïnstalleerd');
    expect(root.textContent).toContain('Installeren / inschakelen');
  });
});
