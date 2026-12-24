import m, { type FactoryComponent } from 'mithril';
import { NumberInput, Select, Switch, TextInput } from 'mithril-materialized';

import type { SemanticClient } from '../../api/client/semantic-client.ts';
import { getLocale, t } from '../../i18n';
import type {
  LlmApiCapability,
  LlmEndpointLocality,
  LlmModelLimits,
  LlmProfile,
  LlmProfilePreset,
  LlmWireProtocol,
  OrphanLlmCredentialDisposition,
  SaveLlmProfileRequest,
} from '../../models';

import type { LlmDiscoveredEndpoint } from './llm-discovery';

export interface LlmProfileManagementAttrs {
  readonly client: SemanticClient;
  readonly discoveredEndpoint?: LlmDiscoveredEndpoint | undefined;
  readonly onSaveHandlerChange?: (handler: (() => Promise<boolean>) | undefined) => void;
  /** Called after an endpoint, its consent, or the active endpoint changes (0322). */
  readonly onChanged?: () => void;
  /**
   * Set by the roles section to open this editor with one provider's preset (0325): the picture model
   * is chosen there, and the provider behind it may not have an endpoint yet.
   */
  readonly openPreset?:
    | { presetId: string; revision: number; deferModelDiscovery?: boolean }
    | undefined;
}

interface EditorState {
  profileId?: string;
  request: SaveLlmProfileRequest;
  apiKey: string;
}

/** Give identically named connections distinct labels without changing stored names. */
export function connectionLabel(profile: LlmProfile, profiles: readonly LlmProfile[]): string {
  return profiles.filter((candidate) => candidate.name === profile.name).length > 1
    ? `${profile.name} (${profile.id.slice(-8)})`
    : profile.name;
}

export function errorMessage(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (
    typeof error === 'object' &&
    error !== null &&
    'message' in error &&
    typeof error.message === 'string'
  ) {
    return error.message;
  }
  return t('llmProfiles', 'unknownError');
}

function requestFromPreset(preset: LlmProfilePreset): SaveLlmProfileRequest {
  return {
    name: preset.name,
    preset: preset.preset,
    baseUrl: preset.baseUrl,
    deployment: preset.deployment ?? null,
    apiVersion: preset.apiVersion ?? null,
    model: preset.model,
    credential: null,
    advanced: structuredClone(preset.advanced),
    capabilities: [...preset.capabilities],
    redactFilenames: preset.redactFilenames,
    // A preset names no protocol of its own unless it needs one (Ollama): the address decides.
    protocol:
      preset.protocol === undefined || preset.protocol === DEFAULT_WIRE_PROTOCOL
        ? null
        : preset.protocol,
    toolDialect: null,
  };
}

/** The names the agent's tools can be presented in (task 0423); `canonical` is our own. */
const TOOL_DIALECTS = ['canonical', 'qwen-code'] as const;
type ToolDialect = (typeof TOOL_DIALECTS)[number];

/** What a profile speaks when nothing says otherwise. */
const DEFAULT_WIRE_PROTOCOL: LlmWireProtocol = 'open_ai_chat';

/** Left to the address when saving: the person chose none. */
const AUTOMATIC_PROTOCOL = 'auto';

/** The wire protocols a profile may speak (task 0466), in the order the dropdown lists them. */
const WIRE_PROTOCOLS: readonly LlmWireProtocol[] = [
  DEFAULT_WIRE_PROTOCOL,
  'anthropic_messages',
  'open_ai_responses',
  'gemini',
];

/**
 * The dropdown's choices: automatic, then the protocols. Ollama is no choice here (its preset
 * sets it), but a profile that has it keeps it listed, so showing it never changes it.
 */
export function wireProtocolChoices(
  current: LlmWireProtocol | null | undefined,
): (LlmWireProtocol | 'auto')[] {
  return [
    AUTOMATIC_PROTOCOL,
    ...WIRE_PROTOCOLS,
    ...(current === 'ollama' ? (['ollama'] as const) : []),
  ];
}

function requestFromProfile(profile: LlmProfile): SaveLlmProfileRequest {
  return {
    name: profile.name,
    preset: profile.preset,
    baseUrl: profile.baseUrl,
    deployment: profile.deployment ?? null,
    apiVersion: profile.apiVersion ?? null,
    model: profile.model,
    credential: null,
    advanced: structuredClone(profile.advanced),
    capabilities: [...profile.capabilities],
    redactFilenames: profile.redactFilenames,
    protocol: profile.protocol ?? DEFAULT_WIRE_PROTOCOL,
    toolDialect: profile.toolDialect ?? null,
  };
}

function withCapability(
  capabilities: readonly LlmApiCapability[],
  capability: LlmApiCapability,
  enabled: boolean,
): LlmApiCapability[] {
  const next = new Set(capabilities);
  if (enabled) next.add(capability);
  else next.delete(capability);
  return [...next];
}

/** The two images contracts an endpoint may answer; exactly one describes it. */
export type ImagesApiStyle = 'imageGenerations' | 'dashscopeTasks';

const IMAGES_API_STYLES: readonly ImagesApiStyle[] = ['imageGenerations', 'dashscopeTasks'];

/**
 * Records which images contract an endpoint answers. An endpoint speaks one of them, so the other
 * is dropped; an endpoint saved before either was recorded uses the OpenAI-style one.
 */
export function withImagesApi(
  capabilities: readonly LlmApiCapability[],
  style: ImagesApiStyle,
): LlmApiCapability[] {
  return [
    ...capabilities.filter(
      (capability) => !IMAGES_API_STYLES.includes(capability as ImagesApiStyle),
    ),
    style,
  ];
}

/** Which images contract a draft advertises, defaulting to the one every endpoint today answers. */
export function imagesApiOf(capabilities: readonly LlmApiCapability[]): ImagesApiStyle {
  return capabilities.includes('dashscopeTasks') ? 'dashscopeTasks' : 'imageGenerations';
}

const TOKEN_PRESETS = [
  [1_024, '1k'],
  [2_048, '2k'],
  [4_096, '4k'],
  [8_192, '8k'],
  [16_384, '16k'],
  [32_768, '32k'],
  [65_536, '64k'],
  [131_072, '128k'],
  [262_144, '256k'],
  [524_288, '512k'],
  [1_048_576, '1M'],
] as const;
const FALLBACK_CONTEXT_CAP = 1_048_576;
const FALLBACK_OUTPUT_CAP = 1_048_576;
/** The answer-limit choice that sends no cap (the default): answers are never cut off. */
const NO_ANSWER_LIMIT = 'none';

function tokenCount(value: number): string {
  return new Intl.NumberFormat(getLocale()).format(value);
}

function tokenOptions(
  value: number,
  minimum: number,
  maximum: number,
): { id: string; label: string }[] {
  const choices: { id: string; label: string }[] = TOKEN_PRESETS.filter(
    ([tokens]) => tokens >= minimum && tokens <= maximum,
  ).map(([tokens, label]) => ({ id: String(tokens), label }));
  if (value > 0 && !choices.some(({ id }) => id === String(value))) {
    choices.push({
      id: String(value),
      label: t('llmProfiles', 'currentLimit', { tokens: tokenCount(value) }),
    });
  }
  choices.push({ id: 'custom', label: t('llmProfiles', 'customLimit') });
  return choices;
}

function downloadExport(profile: LlmProfile, value: unknown): void {
  const blob = new Blob([JSON.stringify(value, null, 2)], { type: 'application/json' });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement('a');
  anchor.href = url;
  anchor.download = `${profile.name.replaceAll(/[^a-z0-9]+/gi, '-').toLowerCase() || 'llm-profile'}.json`;
  anchor.click();
  URL.revokeObjectURL(url);
}

export const LlmProfileManagement: FactoryComponent<LlmProfileManagementAttrs> = () => {
  let presets: LlmProfilePreset[] = [];
  let profiles: LlmProfile[] = [];
  let editor: EditorState | undefined;
  let selectedId: string | undefined;
  let loading = true;
  let busy = false;
  let advanced = false;
  let consent = false;
  let deleteDisposition: OrphanLlmCredentialDisposition = 'delete';
  let message: string | undefined;
  let error: string | undefined;
  let dirty = false;
  let deletePendingId: string | undefined;
  let availableModels: string[] = [];
  let modelTestRevision = 0;
  let customContext = false;
  let customOutput = false;
  let modelLimits: LlmModelLimits | undefined;
  let contextEdited = false;
  /** The provider choice the roles section asked for, and whether it has been applied yet. */
  let pendingPreset: LlmProfileManagementAttrs['openPreset'];
  let openedPresetRevision: number | undefined;
  let userEdited = false;

  /**
   * Opens the editor with a provider's preset. The presets have to be loaded first, so a request that
   * arrives before they are is kept and applied as soon as they are.
   */
  function applyOpenPreset(
    client: SemanticClient,
    request: LlmProfileManagementAttrs['openPreset'],
  ): void {
    if (request === undefined || request.revision === openedPresetRevision) return;
    if (presets.length === 0) {
      pendingPreset = request;
      return;
    }
    openedPresetRevision = request.revision;
    pendingPreset = undefined;
    choosePreset(client, request.presetId, request.deferModelDiscovery);
    m.redraw();
  }

  function clearAvailableModels(): void {
    modelTestRevision += 1;
    availableModels = [];
    modelLimits = undefined;
  }

  async function load(client: SemanticClient, discovered?: LlmDiscoveredEndpoint): Promise<void> {
    loading = true;
    error = undefined;
    try {
      [presets, profiles] = await Promise.all([
        client.listLlmProfilePresets(),
        client.listLlmProfiles(),
      ]);
      if (pendingPreset !== undefined) applyOpenPreset(client, pendingPreset);
      if (discovered !== undefined && !userEdited) {
        const saved = profiles.find(
          (profile) =>
            profile.preset === discovered.preset &&
            profile.baseUrl === discovered.baseUrl &&
            profile.model === discovered.model &&
            !profile.hasCredential,
        );
        if (saved !== undefined) selectProfile(saved);
      }
      if (editor === undefined) {
        const saved = profiles[0];
        const preset = presets[0];
        if (saved !== undefined) {
          selectProfile(saved);
          discoverModels(client, saved);
        } else if (preset !== undefined) {
          editor = { request: requestFromPreset(preset), apiKey: '' };
          discoverDraftModels(client);
        }
      }
    } catch (reason) {
      error = errorMessage(reason);
    } finally {
      loading = false;
      m.redraw();
    }
  }

  function selectProfile(profile: LlmProfile): void {
    deletePendingId = undefined;
    consentPending = false;
    selectedId = profile.id;
    editor = { profileId: profile.id, request: requestFromProfile(profile), apiKey: '' };
    dirty = false;
    userEdited = false;
    customContext = false;
    customOutput = false;
    contextEdited = false;
    clearAvailableModels();
    consent = false;
    message = undefined;
    error = undefined;
  }

  function discoverModels(client: SemanticClient, profile: LlmProfile): void {
    if (
      profile.locality !== 'loopback' ||
      !profile.capabilities.includes('modelDiscovery') ||
      profile.preset === 'azureOpenAi'
    ) {
      discoverLimits(client);
      return;
    }
    const revision = modelTestRevision;
    const isCurrent = () => revision === modelTestRevision && selectedId === profile.id && !dirty;
    void run(
      async () => {
        const models = await client.discoverLlmProfileModels(profile.id);
        if (isCurrent()) {
          availableModels = models;
          discoverLimits(client);
        }
      },
      isCurrent,
      true,
    );
  }

  function discoverDraftModels(client: SemanticClient): void {
    if (
      editor === undefined ||
      !editor.request.capabilities.includes('modelDiscovery') ||
      editor.request.preset === 'azureOpenAi'
    ) {
      return;
    }
    const revision = modelTestRevision;
    const request = {
      ...editor.request,
      credential: editor.apiKey.trim() === '' ? null : { apiKey: editor.apiKey },
    };
    const isCurrent = () => revision === modelTestRevision && selectedId === undefined;
    void run(
      async () => {
        const models = await client.discoverLlmProfileDraftModels(request);
        if (!isCurrent()) return;
        availableModels = models;
        if (editor !== undefined && editor.request.model.trim() === '' && models[0] !== undefined) {
          editor = {
            ...editor,
            request: { ...editor.request, model: models[0] },
          };
          dirty = true;
        }
        discoverLimits(client);
      },
      isCurrent,
      true,
    );
  }

  function discoverLimits(client: SemanticClient): void {
    if (editor === undefined || editor.request.model.trim() === '') return;
    if (
      editor.profileId !== undefined &&
      profiles.find((profile) => profile.id === editor?.profileId)?.hasCredential &&
      editor.apiKey.trim() === ''
    )
      return;
    const revision = modelTestRevision;
    const request = {
      ...editor.request,
      credential: editor.apiKey.trim() === '' ? null : { apiKey: editor.apiKey },
    };
    const isCurrent = () => revision === modelTestRevision;
    void run(
      async () => {
        const limits = await client.discoverLlmProfileDraftModelLimits(request);
        if (!isCurrent() || editor === undefined) return;
        modelLimits = limits;
        if (editor.profileId !== undefined) return;
        const defaults = presets.find(
          (preset) => preset.preset === editor?.request.preset,
        )?.advanced;
        const contextWindow = !contextEdited
          ? (limits.contextWindow ??
            defaults?.contextWindow ??
            editor.request.advanced.contextWindow)
          : editor.request.advanced.contextWindow;
        // The answer limit is never filled in from the model: no limit is the default, so an
        // answer is never cut off unless the person chooses a cap.
        if (contextWindow !== editor.request.advanced.contextWindow) {
          editor = {
            ...editor,
            request: {
              ...editor.request,
              advanced: { ...editor.request.advanced, contextWindow },
            },
          };
          dirty = true;
        }
      },
      isCurrent,
      true,
    );
  }

  function choosePreset(
    client: SemanticClient,
    presetId: string,
    deferModelDiscovery = false,
  ): void {
    const preset = presets.find((candidate) => candidate.preset === presetId);
    if (preset === undefined) return;
    selectedId = undefined;
    editor = { request: requestFromPreset(preset), apiKey: '' };
    dirty = true;
    userEdited = true;
    customContext = false;
    customOutput = false;
    contextEdited = false;
    clearAvailableModels();
    consent = false;
    message = undefined;
    if (!deferModelDiscovery) discoverDraftModels(client);
  }

  async function run(
    action: () => Promise<void>,
    isCurrent: () => boolean = () => true,
    preserveMessage = false,
  ): Promise<void> {
    busy = true;
    error = undefined;
    if (!preserveMessage) message = undefined;
    try {
      await action();
    } catch (reason) {
      if (isCurrent()) error = errorMessage(reason);
    } finally {
      busy = false;
      m.redraw();
    }
  }

  /** A saved profile whose consent grant failed: saving again must confirm consent first. */
  let consentPending = false;
  /** Backend classification per URL, cached: the editor never re-derives the local/cloud rule. */
  const localities = new Map<string, LlmEndpointLocality>();
  const classifying = new Set<string>();

  async function classifyNow(
    client: SemanticClient,
    baseUrl: string,
  ): Promise<LlmEndpointLocality> {
    const known = localities.get(baseUrl);
    if (known !== undefined) return known;
    try {
      const locality = await client.classifyLlmEndpoint(baseUrl);
      localities.set(baseUrl, locality);
      return locality;
    } catch {
      // An unclassifiable URL is treated as cloud, so consent is asked before anything is saved.
      return 'cloud';
    }
  }

  /** The cached locality, or undefined while the backend is still answering. */
  function localityOf(client: SemanticClient, baseUrl: string): LlmEndpointLocality | undefined {
    const known = localities.get(baseUrl);
    if (known !== undefined) return known;
    if (!classifying.has(baseUrl)) {
      classifying.add(baseUrl);
      void classifyNow(client, baseUrl).then(() => {
        classifying.delete(baseUrl);
        m.redraw();
      });
    }
    return undefined;
  }

  /** Records a saved profile so a retry updates it instead of creating a second one (0322). */
  function recordSaved(saved: LlmProfile): void {
    const index = profiles.findIndex((profile) => profile.id === saved.id);
    if (index < 0) profiles = [...profiles, saved];
    else profiles = profiles.map((profile) => (profile.id === saved.id ? saved : profile));
    selectProfile(saved);
  }

  /**
   * Saves the open connection. `explicit` is the connection's own Save button; the Settings
   * dialog's Save passes false and skips a new connection without a model, which is a draft the
   * person has not finished (or not started), rather than failing the whole dialog.
   */
  async function save(attrs: LlmProfileManagementAttrs, explicit = false): Promise<boolean> {
    const client = attrs.client;
    const current = editor;
    if (current === undefined) return true;
    if (!explicit && current.profileId === undefined && current.request.model.trim() === '') {
      return true;
    }
    const stored = profiles.find((profile) => profile.id === current.profileId);
    const locality = await classifyNow(client, current.request.baseUrl);
    // Consent is given in this editor when a cloud host is saved, and again when it changes (0322).
    const needsConsent =
      locality === 'cloud' &&
      (stored === undefined ||
        stored.consentedHost == null ||
        stored.baseUrl !== current.request.baseUrl);
    // Nothing changed and no grant is pending: nothing to save.
    if (!dirty && !consentPending) return true;
    if (needsConsent && !consent) {
      error = t('llmProfiles', 'consentRequired');
      return false;
    }
    // A connection needs a model; without one the backend only says the settings are not valid.
    if (current.request.model.trim() === '') {
      error = t('llmProfiles', 'modelRequired');
      return false;
    }
    busy = true;
    error = undefined;
    message = undefined;
    try {
      let saved: LlmProfile | undefined = stored;
      if (dirty) {
        const payload: SaveLlmProfileRequest = {
          ...current.request,
          credential: current.apiKey.trim() === '' ? null : { apiKey: current.apiKey },
        };
        saved =
          current.profileId === undefined
            ? await client.createLlmProfile(payload)
            : await client.updateLlmProfile(current.profileId, payload);
        recordSaved(saved);
      }
      if (saved === undefined) return true;
      if (needsConsent) {
        try {
          saved = await client.grantLlmProfileConsent(saved.id);
        } catch (reason) {
          consentPending = true;
          throw reason;
        }
        recordSaved(saved);
      }
      consentPending = false;
      discoverModels(client, saved);
      attrs.onChanged?.();
      message = t('llmProfiles', 'saved');
      return true;
    } catch (reason) {
      error = errorMessage(reason);
      return false;
    } finally {
      busy = false;
      m.redraw();
    }
  }

  function updateRequest(patch: Partial<SaveLlmProfileRequest>): void {
    if (editor === undefined) return;
    modelTestRevision += 1;
    // Consent is bound to the host it was ticked for; a different host must be confirmed again.
    if (patch.baseUrl !== undefined && patch.baseUrl !== editor.request.baseUrl) consent = false;
    editor = { ...editor, request: { ...editor.request, ...patch } };
    dirty = true;
    userEdited = true;
  }

  function updateApiKey(apiKey: string): void {
    if (editor === undefined) return;
    modelTestRevision += 1;
    editor = { ...editor, apiKey };
    dirty = true;
    userEdited = true;
  }

  return {
    oninit: ({ attrs }) => {
      attrs.onSaveHandlerChange?.(() => save(attrs));
      pendingPreset = attrs.openPreset;
      void load(attrs.client);
    },
    onbeforeupdate: ({ attrs }, { attrs: previous }) => {
      if (attrs.discoveredEndpoint !== previous.discoveredEndpoint) {
        void load(attrs.client, attrs.discoveredEndpoint);
      }
    },
    onupdate: ({ attrs }) => applyOpenPreset(attrs.client, attrs.openPreset),
    onremove: ({ attrs }) => attrs.onSaveHandlerChange?.(undefined),
    view: ({ attrs }) => {
      if (loading) return m('p', t('llmProfiles', 'loading'));
      if (editor === undefined) return m('p', t('llmProfiles', 'unavailable'));
      const active = profiles.find((profile) => profile.id === selectedId);
      const activeIsDefault = active !== undefined && profiles[0]?.id === active.id;
      const request = editor.request;
      const locality =
        localityOf(attrs.client, request.baseUrl) ??
        (active?.baseUrl === request.baseUrl ? active.locality : undefined);
      // Until the backend answers, the consent block stays visible: the safe default.
      const cloudDraft = locality !== 'loopback';
      const hostConsented =
        active !== undefined && active.baseUrl === request.baseUrl && active.consentedHost != null;
      const customHeaders = request.advanced.customHeaders;
      const modelOptions =
        availableModels.length === 0
          ? []
          : request.model.trim() === '' || availableModels.includes(request.model)
            ? availableModels
            : [request.model, ...availableModels];
      const contextCap = Math.min(
        modelLimits?.contextWindow ?? FALLBACK_CONTEXT_CAP,
        modelLimits?.contextWindowCap ?? FALLBACK_CONTEXT_CAP,
      );
      const outputCap = Math.min(
        modelLimits?.maximumAnswerTokens ?? FALLBACK_OUTPUT_CAP,
        modelLimits?.maximumAnswerTokensCap ?? FALLBACK_OUTPUT_CAP,
        Math.max(1, Math.floor(request.advanced.contextWindow / 2)),
      );
      return m('.fm-llm-profiles', { 'aria-label': t('llmProfiles', 'connectionsTitle') }, [
        m('p', t('llmProfiles', 'description')),
        m('.fm-llm-profile-list', [
          profiles.length === 0
            ? m('p', t('llmProfiles', 'none'))
            : profiles.map((profile) =>
                m(
                  'button.fm-semantic-action',
                  {
                    type: 'button',
                    'aria-pressed': selectedId === profile.id,
                    title: `${profile.baseUrl} — ${profile.id}`,
                    onclick: () => {
                      selectProfile(profile);
                      discoverModels(attrs.client, profile);
                    },
                  },
                  `${connectionLabel(profile, profiles)} · ${
                    profile.locality === 'loopback'
                      ? t('llmProfiles', 'local')
                      : t('llmProfiles', 'cloud')
                  }${profile.hasCredential ? ` · ${t('llmProfiles', 'credentialStored')}` : ''}`,
                ),
              ),
          m(
            'button.fm-semantic-action',
            {
              type: 'button',
              onclick: () => {
                const preset = presets[0];
                if (preset !== undefined) choosePreset(attrs.client, preset.preset);
              },
            },
            t('llmProfiles', 'newProfile'),
          ),
        ]),
        m('.fm-llm-profile-fields', [
          m(Select<string>, {
            className: 'fm-llm-field',
            label: t('llmProfiles', 'preset'),
            options: presets.map((preset) => ({ id: preset.preset, label: preset.name })),
            checkedId: request.preset,
            onchange: ([value]) => value !== undefined && choosePreset(attrs.client, value),
          }),
          m(TextInput, {
            className: 'fm-llm-field',
            label: t('llmProfiles', 'name'),
            value: request.name,
            oninput: (value: string) => updateRequest({ name: value }),
          }),
        ]),
        m('.fm-llm-profile-fields', [
          m(TextInput, {
            className: 'fm-llm-field',
            label: t('llmProfiles', 'baseUrl'),
            value: request.baseUrl,
            oninput: (value: string) => {
              clearAvailableModels();
              updateRequest({ baseUrl: value });
            },
            onchange: () => discoverLimits(attrs.client),
          }),
          modelOptions.length === 0
            ? m(TextInput, {
                className: 'fm-llm-field',
                label: t('llmProfiles', 'model'),
                value: request.model,
                oninput: (value: string) => {
                  modelLimits = undefined;
                  updateRequest({ model: value });
                },
                onchange: () => discoverLimits(attrs.client),
              })
            : m(Select<string>, {
                className: 'fm-llm-field',
                label: t('llmProfiles', 'model'),
                options: modelOptions.map((model) => ({ id: model, label: model })),
                checkedId: request.model,
                onchange: ([value]) => {
                  if (value === undefined) return;
                  modelLimits = undefined;
                  updateRequest({ model: value });
                  discoverLimits(attrs.client);
                },
              }),
        ]),
        request.preset === 'azureOpenAi'
          ? m('.fm-llm-profile-fields', [
              m(TextInput, {
                className: 'fm-llm-field',
                label: t('llmProfiles', 'deployment'),
                value: request.deployment ?? '',
                oninput: (value: string) => updateRequest({ deployment: value }),
              }),
              m(TextInput, {
                className: 'fm-llm-field',
                label: t('llmProfiles', 'apiVersion'),
                value: request.apiVersion ?? '',
                oninput: (value: string) => updateRequest({ apiVersion: value }),
              }),
            ])
          : undefined,
        m('.fm-llm-profile-fields', [
          m(TextInput, {
            className: 'fm-llm-field',
            type: 'password',
            label: active?.hasCredential
              ? t('llmProfiles', 'replaceApiKey')
              : t('llmProfiles', 'apiKey'),
            value: editor.apiKey,
            autocomplete: 'off',
            oninput: updateApiKey,
          }),
        ]),
        m(
          'button.fm-semantic-action',
          { type: 'button', onclick: () => (advanced = !advanced), 'aria-expanded': advanced },
          t('llmProfiles', 'advanced'),
        ),
        advanced
          ? m('.fm-llm-advanced-settings', [
              m('.fm-llm-profile-fields', [
                m(Select<string>, {
                  className: 'fm-llm-field',
                  label: t('llmProfiles', 'contextWindow'),
                  options: tokenOptions(request.advanced.contextWindow, 8_192, contextCap),
                  checkedId: customContext ? 'custom' : String(request.advanced.contextWindow),
                  onchange: ([value]) => {
                    if (value === undefined) return;
                    customContext = value === 'custom';
                    if (!customContext) {
                      contextEdited = true;
                      updateRequest({
                        advanced: { ...request.advanced, contextWindow: Number(value) },
                      });
                    }
                  },
                }),
                m(Select<string>, {
                  className: 'fm-llm-field',
                  label: t('llmProfiles', 'maximumAnswerTokens'),
                  options: [
                    { id: NO_ANSWER_LIMIT, label: t('llmProfiles', 'noAnswerLimit') },
                    ...tokenOptions(request.advanced.maximumAnswerTokens ?? 0, 1_024, outputCap),
                  ],
                  checkedId: customOutput
                    ? 'custom'
                    : String(request.advanced.maximumAnswerTokens ?? NO_ANSWER_LIMIT),
                  onchange: ([value]) => {
                    if (value === undefined) return;
                    customOutput = value === 'custom';
                    if (!customOutput) {
                      updateRequest({
                        advanced: {
                          ...request.advanced,
                          maximumAnswerTokens: value === NO_ANSWER_LIMIT ? null : Number(value),
                        },
                      });
                    }
                  },
                }),
                m(NumberInput, {
                  className: 'fm-llm-field',
                  label: t('llmProfiles', 'temperature'),
                  min: 0,
                  max: 2,
                  step: 0.1,
                  value: request.advanced.temperature,
                  oninput: (value: number) =>
                    updateRequest({ advanced: { ...request.advanced, temperature: value } }),
                }),
                m(NumberInput, {
                  className: 'fm-llm-field',
                  label: t('llmProfiles', 'timeout'),
                  min: 1,
                  max: 600,
                  value: request.advanced.timeoutSeconds,
                  oninput: (value: number) =>
                    updateRequest({ advanced: { ...request.advanced, timeoutSeconds: value } }),
                }),
              ]),
              customContext || customOutput
                ? m('.fm-llm-profile-fields', [
                    customContext
                      ? m(NumberInput, {
                          className: 'fm-llm-field',
                          label: t('llmProfiles', 'customContextWindow'),
                          min: 1,
                          max: contextCap,
                          value: request.advanced.contextWindow,
                          oninput: (value: number) => {
                            contextEdited = true;
                            updateRequest({
                              advanced: { ...request.advanced, contextWindow: value },
                            });
                          },
                        })
                      : undefined,
                    customOutput
                      ? m(NumberInput, {
                          className: 'fm-llm-field',
                          label: t('llmProfiles', 'customAnswerTokens'),
                          min: 1,
                          max: outputCap,
                          value: request.advanced.maximumAnswerTokens ?? outputCap,
                          oninput: (value: number) => {
                            updateRequest({
                              advanced: { ...request.advanced, maximumAnswerTokens: value },
                            });
                          },
                        })
                      : undefined,
                  ])
                : undefined,
              m('p', t('llmProfiles', 'contextLimitHint')),
              m('p', t('llmProfiles', 'outputLimitHint')),
              m(
                'p',
                modelLimits?.contextWindow != null && modelLimits?.maximumAnswerTokens != null
                  ? t('llmProfiles', 'modelLimitsKnown', {
                      context: tokenCount(modelLimits.contextWindow),
                      output: tokenCount(modelLimits.maximumAnswerTokens),
                    })
                  : modelLimits?.contextWindow != null
                    ? t('llmProfiles', 'modelContextKnown', {
                        context: tokenCount(modelLimits.contextWindow),
                      })
                    : modelLimits?.maximumAnswerTokens != null
                      ? t('llmProfiles', 'modelOutputKnown', {
                          output: tokenCount(modelLimits.maximumAnswerTokens),
                        })
                      : t('llmProfiles', 'modelLimitsUnknown'),
              ),
              (modelLimits?.contextWindow != null &&
                request.advanced.contextWindow > modelLimits.contextWindow) ||
              (modelLimits?.maximumAnswerTokens != null &&
                (request.advanced.maximumAnswerTokens ?? 0) > modelLimits.maximumAnswerTokens)
                ? m('p', t('llmProfiles', 'savedLimitAboveModel'))
                : undefined,
              request.advanced.contextWindow >
                (modelLimits?.contextWindowCap ?? FALLBACK_CONTEXT_CAP) ||
              (request.advanced.maximumAnswerTokens ?? 0) >
                (modelLimits?.maximumAnswerTokensCap ?? FALLBACK_OUTPUT_CAP)
                ? m('p', t('llmProfiles', 'savedLimitAboveBackend'))
                : undefined,
              m(Select<string>, {
                label: t('llmProfiles', 'tlsPolicy'),
                options: [
                  {
                    id: 'requireValidCertificate',
                    label: t('llmProfiles', 'validCertificate'),
                  },
                  { id: 'requireHttps', label: t('llmProfiles', 'requireHttps') },
                ],
                checkedId: request.advanced.tlsPolicy,
                onchange: ([value]) =>
                  value !== undefined &&
                  updateRequest({
                    advanced: {
                      ...request.advanced,
                      tlsPolicy: value as SaveLlmProfileRequest['advanced']['tlsPolicy'],
                    },
                  }),
              }),
              ['openai-organization', 'openai-project', 'x-request-source'].map((header) =>
                m(TextInput, {
                  label: header,
                  value: customHeaders[header] ?? '',
                  oninput: (value: string) => {
                    const next = { ...customHeaders };
                    if (value.trim() === '') delete next[header];
                    else next[header] = value;
                    updateRequest({ advanced: { ...request.advanced, customHeaders: next } });
                  },
                }),
              ),
              m(Switch, {
                label: t('llmProfiles', 'modelDiscovery'),
                checked: request.capabilities.includes('modelDiscovery'),
                onchange: (checked: boolean) => {
                  clearAvailableModels();
                  updateRequest({
                    capabilities: withCapability(request.capabilities, 'modelDiscovery', checked),
                  });
                },
              }),
              m(Switch, {
                label: t('llmProfiles', 'responsesCapability'),
                checked: request.capabilities.includes('responses'),
                onchange: (checked: boolean) =>
                  updateRequest({
                    capabilities: withCapability(request.capabilities, 'responses', checked),
                  }),
              }),
              // Ollama reports image input per model, so only other endpoints ask the person.
              request.preset === 'ollama'
                ? undefined
                : m(Switch, {
                    label: t('llmProfiles', 'visionCapability'),
                    checked: request.capabilities.includes('vision'),
                    onchange: (checked: boolean) =>
                      updateRequest({
                        capabilities: withCapability(request.capabilities, 'vision', checked),
                      }),
                  }),
              m(Select<string>, {
                label: t('llmProfiles', 'imagesApi'),
                options: [
                  { id: 'imageGenerations', label: t('llmProfiles', 'imagesApiOpenAi') },
                  { id: 'dashscopeTasks', label: t('llmProfiles', 'imagesApiDashscope') },
                ],
                checkedId: imagesApiOf(request.capabilities),
                onchange: ([value]) =>
                  value !== undefined &&
                  updateRequest({
                    capabilities: withImagesApi(request.capabilities, value as ImagesApiStyle),
                  }),
              }),
              m('p', t('llmProfiles', 'imagesApiHint')),
              request.preset === 'ollama'
                ? undefined
                : m(Select<LlmWireProtocol | typeof AUTOMATIC_PROTOCOL>, {
                    label: t('llmProfiles', 'wireProtocol'),
                    options: wireProtocolChoices(request.protocol).map((id) => ({
                      id,
                      label: t('llmProfiles', `wireProtocol_${id}`),
                    })),
                    checkedId: request.protocol ?? AUTOMATIC_PROTOCOL,
                    onchange: ([value]) =>
                      value !== undefined &&
                      updateRequest({ protocol: value === AUTOMATIC_PROTOCOL ? null : value }),
                  }),
              m('p', t('llmProfiles', 'wireProtocolHint')),
              m(Select<ToolDialect>, {
                label: t('llmProfiles', 'toolDialect'),
                options: TOOL_DIALECTS.map((id) => ({
                  id,
                  label: id === 'canonical' ? t('llmProfiles', 'toolDialectOwn') : 'Qwen Code',
                })),
                checkedId: (request.toolDialect as ToolDialect | null | undefined) ?? 'canonical',
                onchange: ([value]) =>
                  value !== undefined &&
                  updateRequest({ toolDialect: value === 'canonical' ? null : value }),
              }),
              m('p', t('llmProfiles', 'toolDialectHint')),
              m(Switch, {
                label: t('llmProfiles', 'redactFilenames'),
                checked: request.redactFilenames,
                onchange: (checked: boolean) => updateRequest({ redactFilenames: checked }),
              }),
            ])
          : undefined,
        cloudDraft
          ? m('.fm-llm-consent', [
              m('p', t('llmProfiles', 'cloudDisclosure', { host: request.baseUrl })),
              m(Switch, {
                label: t('llmProfiles', 'confirmConsent'),
                checked: consent || hostConsented,
                disabled: hostConsented,
                onchange: (checked: boolean) => {
                  consent = checked;
                },
              }),
            ])
          : undefined,
        m('.fm-llm-profile-actions.fm-form-actions', [
          request.capabilities.includes('modelDiscovery') && request.preset !== 'azureOpenAi'
            ? m(
                'button.fm-semantic-action',
                {
                  type: 'button',
                  disabled: busy,
                  onclick: () => {
                    clearAvailableModels();
                    if (active !== undefined && !dirty) discoverModels(attrs.client, active);
                    else discoverDraftModels(attrs.client);
                  },
                },
                t('llmProfiles', 'discoverModels'),
              )
            : undefined,
          active === undefined
            ? undefined
            : m(
                'button.fm-semantic-action',
                {
                  type: 'button',
                  disabled: busy || dirty,
                  onclick: () => {
                    const testedProfileId = active.id;
                    clearAvailableModels();
                    const revision = modelTestRevision;
                    const isCurrent = () =>
                      revision === modelTestRevision && selectedId === testedProfileId;
                    void run(async () => {
                      const result = await attrs.client.testLlmProfile(testedProfileId);
                      if (!isCurrent()) return;
                      availableModels = result.availableModels ?? [];
                      message = result.success
                        ? t('llmProfiles', 'testSucceeded')
                        : t('llmProfiles', 'testFailed', {
                            category: result.category ?? 'transport',
                          });
                    }, isCurrent);
                  },
                },
                t('llmProfiles', 'test'),
              ),
          active === undefined
            ? undefined
            : m(
                'button.fm-semantic-action',
                {
                  type: 'button',
                  disabled:
                    busy ||
                    (activeIsDefault &&
                      (active.locality === 'loopback' || active.consentedHost != null)) ||
                    (active.locality === 'cloud' && active.consentedHost == null && !consent),
                  onclick: () =>
                    void run(async () => {
                      const activated = await attrs.client.activateLlmProfile(active.id, consent);
                      profiles = [
                        activated,
                        ...profiles.filter((profile) => profile.id !== activated.id),
                      ];
                      selectProfile(activated);
                      attrs.onChanged?.();
                      message = t('llmProfiles', 'activated');
                    }),
                },
                t('llmProfiles', activeIsDefault ? 'defaultProfile' : 'activate'),
              ),
          active === undefined || !advanced
            ? undefined
            : m(
                'button.fm-semantic-action',
                {
                  type: 'button',
                  disabled: busy,
                  onclick: () =>
                    void run(async () => {
                      const clone = await attrs.client.cloneLlmProfile(active.id);
                      profiles = [...profiles, clone];
                      selectProfile(clone);
                    }),
                },
                t('llmProfiles', 'clone'),
              ),
          active === undefined || !advanced
            ? undefined
            : m(
                'button.fm-semantic-action',
                {
                  type: 'button',
                  disabled: busy,
                  onclick: () =>
                    void run(async () =>
                      downloadExport(active, await attrs.client.exportLlmProfile(active.id)),
                    ),
                },
                t('llmProfiles', 'export'),
              ),
          active === undefined
            ? undefined
            : m(
                'button.btn-flat',
                {
                  type: 'button',
                  disabled: busy,
                  onclick: () => {
                    deletePendingId = active.id;
                  },
                },
                t('llmProfiles', 'deleteConnection'),
              ),
          m(
            'button.btn-flat.fm-primary-action',
            {
              type: 'button',
              disabled: busy,
              onclick: () => {
                if (editor?.profileId === undefined) dirty = true;
                void save(attrs, true);
              },
            },
            t('llmProfiles', 'saveConnection'),
          ),
        ]),
        active === undefined || deletePendingId !== active.id
          ? undefined
          : m(
              'section.fm-llm-delete-confirmation',
              { 'aria-label': t('llmProfiles', 'deleteConnection') },
              [
                m(
                  'p',
                  t('llmProfiles', 'deleteConnectionQuestion', {
                    name: connectionLabel(active, profiles),
                  }),
                ),
                m('p.fm-llm-role-notice', active.baseUrl),
                m('p.fm-llm-role-notice', t('llmProfiles', 'deleteConnectionHint')),
                m(Select<OrphanLlmCredentialDisposition>, {
                  className: 'fm-llm-field',
                  label: t('llmProfiles', 'credentialOnDelete'),
                  options: [
                    { id: 'delete', label: t('llmProfiles', 'deleteCredential') },
                    { id: 'retain', label: t('llmProfiles', 'retainCredential') },
                  ],
                  checkedId: deleteDisposition,
                  onchange: ([value]) => {
                    if (value !== undefined) deleteDisposition = value;
                  },
                }),
                m('.fm-form-actions', [
                  m(
                    'button.btn-flat',
                    {
                      type: 'button',
                      disabled: busy,
                      onclick: () => {
                        deletePendingId = undefined;
                      },
                    },
                    t('button', 'cancel'),
                  ),
                  m(
                    'button.btn-flat.fm-primary-action',
                    {
                      type: 'button',
                      disabled: busy,
                      onclick: () =>
                        void run(async () => {
                          await attrs.client.deleteLlmProfile(active.id, {
                            credentialDisposition: deleteDisposition,
                          });
                          profiles = profiles.filter((profile) => profile.id !== active.id);
                          deletePendingId = undefined;
                          const remaining = profiles[0];
                          if (remaining !== undefined) selectProfile(remaining);
                          else {
                            selectedId = undefined;
                            const preset = presets[0];
                            if (preset !== undefined)
                              editor = { request: requestFromPreset(preset), apiKey: '' };
                            dirty = false;
                          }
                          attrs.onChanged?.();
                        }),
                    },
                    t('button', 'delete'),
                  ),
                ]),
              ],
            ),
        message === undefined ? undefined : m('p.fm-llm-message', { role: 'status' }, message),
        error === undefined ? undefined : m('p.fm-settings-save-error', { role: 'alert' }, error),
      ]);
    },
  };
};
