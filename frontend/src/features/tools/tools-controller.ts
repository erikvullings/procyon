/**
 * The state of one Tools tab (tasks 0567, 0568) and what its buttons do. Everything typed, pasted
 * or transformed lives only here, until the person copies or saves it; nothing is logged.
 */
import type { ConnectionClient, RecordedClipboard } from '../../api/client/connection-client';
import type { NotesClient } from '../../api/client/notes-client';
import type { VaultClient } from '../../api/client/vault-client';
import type { WorkspaceClient } from '../../api/client/workspace-client';
import { t } from '../../i18n';
import { formatDateTime } from '../../i18n/format';
import type { Location, VaultPasswordOptions } from '../../models';
import { childLocation } from '../snapshots/snapshot-state';
import { secretClipboard } from '../vault/vault-clipboard';
import { type ClipboardContent, contentFromPaste, readClipboardContent } from './clipboard-content';
import {
  type ClipboardHistoryEntry,
  type createSessionHistory,
  sessionHistory,
} from './clipboard-history';
import {
  base64Decode,
  base64Encode,
  formatJson,
  type Hash,
  hashes,
  imageMimeOf,
  minifyJson,
  newUuid,
  parseTimestamp,
  urlDecode,
  urlEncode,
} from './transforms';

export const TOOL_IDS = [
  'clipboard',
  'base64',
  'url',
  'json',
  'hash',
  'password',
  'uuid',
  'timestamp',
] as const;

export type ToolId = (typeof TOOL_IDS)[number];

/** What a transform reads: typed or pasted text, or a file the person picked. */
export type ToolInput =
  | { readonly kind: 'text'; readonly text: string }
  | { readonly kind: 'file'; readonly name: string; readonly bytes: Uint8Array };

export type ToolOutput =
  | { readonly kind: 'text'; readonly text: string }
  | { readonly kind: 'image'; readonly mime: string; readonly bytes: Uint8Array }
  | { readonly kind: 'binary'; readonly bytes: Uint8Array }
  | { readonly kind: 'invalid' };

export type Direction = 'encode' | 'decode';

export interface ToolsState {
  tool: ToolId;
  input: ToolInput;
  clipboard: ClipboardContent | undefined;
  /** What was on the clipboard before, newest first; memory only. */
  history: readonly ClipboardHistoryEntry[];
  /** The host would not let the clipboard be read; only pasting works. */
  clipboardRefused: boolean;
  direction: Direction;
  jsonMode: 'format' | 'minify';
  hashes: readonly Hash[];
  /** This page may not use Web Crypto (plain HTTP from another machine). */
  hashesUnavailable: boolean;
  uuid: string;
  /** Kept here only: never saved, and gone when the tab closes. */
  password: string;
  passwordOptions: VaultPasswordOptions;
  /** Why there is no password, in words for the person. */
  passwordError: string | undefined;
  /** The name a save uses; empty takes the suggestion. */
  fileName: string;
}

export type SaveProblem = 'exists' | 'noNotesFolder' | 'failed';

export type SaveResult =
  | { readonly saved: string }
  | { readonly problem: SaveProblem; readonly message?: string };

export type ToolsClient = Pick<WorkspaceClient, 'createFileWithContent'> &
  Pick<
    ConnectionClient,
    'readOsClipboardFiles' | 'watchesClipboard' | 'readClipboardHistory' | 'clearClipboardHistory'
  > &
  Pick<NotesClient, 'getNotesSetup'> &
  Pick<VaultClient, 'generateVaultPassword' | 'copyVaultSecret' | 'clearVaultSecret'>;

export interface ToolsControllerOptions {
  readonly client: ToolsClient;
  /** Where "Save as file" writes. */
  readonly folder: Location;
  readonly redraw: () => void;
  readonly initialTool?: ToolId;
  readonly now?: () => Date;
  /** Where a host that cannot watch the clipboard remembers what was read. */
  readonly history?: ReturnType<typeof createSessionHistory>;
}

const utf8 = new TextEncoder();

function recorded(entry: RecordedClipboard): ClipboardHistoryEntry {
  const content: ClipboardContent =
    entry.kind === 'image'
      ? { kind: 'image', mime: 'image/png', bytes: base64Decode(entry.png) }
      : entry.kind === 'text'
        ? { kind: 'text', text: entry.text }
        : { kind: 'files', names: entry.names };
  return { id: entry.id, capturedAt: entry.capturedAt, content };
}

const MAX_PASSWORD_LENGTH = 256;

/** The largest file a transform takes; larger ones would stall the page. */
export const MAX_INPUT_BYTES = 10 * 1024 * 1024;

/** A redraw asks for the output again; inputs are replaced, never changed, so this is safe. */
const outputs = new WeakMap<ToolInput, { readonly key: string; readonly output: ToolOutput }>();

export function inputBytes(input: ToolInput): Uint8Array {
  return input.kind === 'file' ? input.bytes : utf8.encode(input.text);
}

export function inputText(input: ToolInput): string {
  return input.kind === 'file' ? new TextDecoder().decode(input.bytes) : input.text;
}

function decoded(bytes: Uint8Array): ToolOutput {
  const mime = imageMimeOf(bytes);
  if (mime !== undefined) return { kind: 'image', mime, bytes };
  try {
    const text = new TextDecoder('utf-8', { fatal: true }).decode(bytes);
    return text.includes('\0') ? { kind: 'binary', bytes } : { kind: 'text', text };
  } catch {
    return { kind: 'binary', bytes };
  }
}

/** The result of the selected transform; nothing while there is no input. */
export function toolOutput(state: ToolsState): ToolOutput | undefined {
  const { tool, input, direction, jsonMode } = state;
  if (tool === 'uuid') return state.uuid === '' ? undefined : { kind: 'text', text: state.uuid };
  if (tool === 'clipboard' || tool === 'hash' || tool === 'password') return undefined;
  if (input.kind === 'text' ? input.text === '' : input.bytes.length === 0) return undefined;
  const key = `${tool} ${direction} ${jsonMode}`;
  const known = outputs.get(input);
  if (known?.key === key) return known.output;
  const output = transform(state);
  if (output !== undefined) outputs.set(input, { key, output });
  return output;
}

function transform(state: ToolsState): ToolOutput | undefined {
  const { tool, input, direction } = state;
  const text = (value: string): ToolOutput => ({ kind: 'text', text: value });
  try {
    switch (tool) {
      case 'base64':
        return direction === 'encode'
          ? text(base64Encode(inputBytes(input)))
          : decoded(base64Decode(inputText(input)));
      case 'url':
        return text(
          direction === 'encode' ? urlEncode(inputText(input)) : urlDecode(inputText(input)),
        );
      case 'json':
        return text(
          state.jsonMode === 'format' ? formatJson(inputText(input)) : minifyJson(inputText(input)),
        );
      case 'timestamp': {
        const date = parseTimestamp(inputText(input));
        if (date === undefined) return { kind: 'invalid' };
        return text(
          [
            `Unix (s): ${Math.floor(date.getTime() / 1000)}`,
            `Unix (ms): ${date.getTime()}`,
            `ISO 8601: ${date.toISOString()}`,
            `${t('tools', 'localTime')}: ${formatDateTime(date)}`,
          ].join('\n'),
        );
      }
      default:
        return undefined;
    }
  } catch {
    return { kind: 'invalid' };
  }
}

const EXTENSIONS: Readonly<Record<string, string>> = {
  'image/png': 'png',
  'image/jpeg': 'jpg',
  'image/gif': 'gif',
  'image/webp': 'webp',
  'image/svg+xml': 'svg',
};

export interface Saveable {
  readonly bytes: Uint8Array;
  readonly suggestedName: string;
}

/** What "Save as file" would write, with the name it proposes. */
export function saveable(state: ToolsState): Saveable | undefined {
  const named = (content: ClipboardContent | ToolOutput | undefined, stem: string) => {
    switch (content?.kind) {
      case 'text':
        return { bytes: utf8.encode(content.text), suggestedName: `${stem}.txt` };
      case 'image':
        return {
          bytes: content.bytes,
          suggestedName: `${stem}.${EXTENSIONS[content.mime] ?? 'img'}`,
        };
      case 'binary':
        return { bytes: content.bytes, suggestedName: `${stem}.bin` };
      default:
        return undefined;
    }
  };
  return state.tool === 'clipboard'
    ? named(state.clipboard, 'clipboard')
    : named(toolOutput(state), 'output');
}

const stamp = (date: Date): string => {
  const two = (value: number) => String(value).padStart(2, '0');
  return `${date.getFullYear()}-${two(date.getMonth() + 1)}-${two(date.getDate())}-${two(date.getHours())}${two(date.getMinutes())}${two(date.getSeconds())}`;
};

function failure(error: unknown): SaveResult {
  const code = (error as { code?: unknown } | undefined)?.code;
  if (code === 'destinationAlreadyExists') return { problem: 'exists' };
  return {
    problem: 'failed',
    ...(error instanceof Error ? { message: error.message } : {}),
  };
}

export function createToolsController(options: ToolsControllerOptions) {
  const { client, folder, redraw } = options;
  const state: ToolsState = {
    tool: options.initialTool ?? 'clipboard',
    input: { kind: 'text', text: '' },
    clipboard: undefined,
    history: client.watchesClipboard ? [] : (options.history ?? sessionHistory).entries(),
    clipboardRefused: false,
    direction: 'encode',
    jsonMode: 'format',
    hashes: [],
    hashesUnavailable: false,
    uuid: '',
    password: '',
    passwordOptions: {
      length: 20,
      lowercase: true,
      uppercase: true,
      digits: true,
      symbols: true,
      avoidLookAlikes: false,
    },
    passwordError: undefined,
    fileName: '',
  };
  const session = options.history ?? sessionHistory;
  let revision: number | undefined;
  /** The recorded entry that is on the clipboard now. */
  let current: ClipboardContent | undefined;
  let hashRequest = 0;
  // Only the newest read of a file or the clipboard may land.
  let inputRequest = 0;
  let clipboardRequest = 0;
  let saving = false;
  let passwordRequest = 0;

  async function newPassword(): Promise<void> {
    const request = ++passwordRequest;
    const options = state.passwordOptions;
    const classes = [options.lowercase, options.uppercase, options.digits, options.symbols].filter(
      Boolean,
    ).length;
    let password = '';
    let error: string | undefined;
    if (classes === 0 || options.length < classes || options.length > MAX_PASSWORD_LENGTH) {
      error = t('tools', 'passwordInvalid');
    } else {
      try {
        password = await client.generateVaultPassword(options);
      } catch (refused) {
        // A server only hands out secrets over a secure connection, for example.
        error = refused instanceof Error ? refused.message : t('tools', 'passwordFailed');
      }
    }
    if (request !== passwordRequest) return;
    state.password = password;
    state.passwordError = error;
    redraw();
  }

  /** A second click while a save runs does nothing. */
  async function once(
    save: () => Promise<SaveResult | undefined>,
  ): Promise<SaveResult | undefined> {
    if (saving) return undefined;
    saving = true;
    try {
      return await save();
    } finally {
      saving = false;
    }
  }

  async function refreshHashes(): Promise<void> {
    const request = ++hashRequest;
    state.hashes = [];
    state.hashesUnavailable = false;
    const bytes = inputBytes(state.input);
    if (state.tool !== 'hash' || bytes.length === 0) return;
    const result = await hashes(bytes).catch(() => undefined);
    if (request !== hashRequest) return;
    state.hashes = result ?? [];
    state.hashesUnavailable = result === undefined;
    redraw();
  }

  function update(patch: Partial<ToolsState>): Promise<void> {
    if ('input' in patch) inputRequest += 1;
    if ('clipboard' in patch) clipboardRequest += 1;
    Object.assign(state, patch);
    redraw();
    return 'tool' in patch || 'input' in patch ? refreshHashes() : Promise.resolve();
  }

  /** Takes over what the host recorded since the last look. */
  async function refreshHistory(reread = false): Promise<void> {
    if (!client.watchesClipboard) {
      if (state.history !== session.entries()) await update({ history: session.entries() });
      return;
    }
    const snapshot = await client.readClipboardHistory(revision, reread).catch(() => null);
    if (snapshot === null) return;
    revision = snapshot.revision;
    // An entry that was edited or picked from the history stays; the current one follows.
    const following = state.clipboard === undefined || state.clipboard === current;
    // Known entries keep their content, so a picked one stays marked.
    const known = new Map(state.history.map((entry) => [entry.id, entry]));
    const history = snapshot.entries.map((entry) => known.get(entry.id) ?? recorded(entry));
    current = snapshot.current ? history[0]?.content : undefined;
    await update({ history, ...(following ? { clipboard: current, fileName: '' } : {}) });
  }

  function remember(content: ClipboardContent): void {
    if (client.watchesClipboard) return;
    session.record(content);
    state.history = session.entries();
  }

  return {
    state,
    folder,
    refreshHistory,
    showEntry: (entry: ClipboardHistoryEntry): Promise<void> =>
      update({ clipboard: entry.content, fileName: '' }),
    async clearHistory(): Promise<void> {
      if (client.watchesClipboard) {
        await client.clearClipboardHistory();
        await refreshHistory();
      } else {
        session.clear();
        await update({ history: session.entries() });
      }
    },
    update,
    newPassword,
    setPasswordOptions(patch: Partial<VaultPasswordOptions>): Promise<void> {
      state.passwordOptions = { ...state.passwordOptions, ...patch };
      return newPassword();
    },
    /** Copies the password marked as secret; the clipboard is cleared again later. */
    async copyPassword(): Promise<boolean> {
      if (state.password === '') return false;
      try {
        await secretClipboard.copy(client, state.password);
        return true;
      } catch {
        return false;
      }
    },
    async select(tool: ToolId): Promise<void> {
      if (tool === 'password' && state.password === '') void newPassword();
      if (tool === 'clipboard') void refreshHistory();
      await update({
        tool,
        fileName: '',
        ...(tool === 'uuid' && state.uuid === '' ? { uuid: newUuid() } : {}),
      });
    },
    newUuid: (): Promise<void> => update({ uuid: newUuid(), fileName: '' }),
    /** False when the file is too large to work with here. */
    async loadFile(file: File): Promise<boolean> {
      if (file.size > MAX_INPUT_BYTES) return false;
      const request = ++inputRequest;
      const bytes = new Uint8Array(await file.arrayBuffer());
      if (request === inputRequest)
        await update({ input: { kind: 'file', name: file.name, bytes } });
      return true;
    },
    async paste(data: DataTransfer): Promise<void> {
      const clipboard = await contentFromPaste(data);
      if (clipboard === undefined) return;
      remember(clipboard);
      await update({ clipboard, fileName: '' });
    },
    /** `quiet` is for the read nobody asked for, when the tab opens: a refusal says nothing. */
    async readClipboard(clipboard?: Clipboard, { quiet = false } = {}): Promise<void> {
      if (client.watchesClipboard) {
        // The host reads it natively: no permission, and no need for a click.
        state.clipboard = undefined;
        revision = undefined;
        await refreshHistory(true);
        return;
      }
      const request = ++clipboardRequest;
      try {
        const content = await readClipboardContent(
          async () => (await client.readOsClipboardFiles()).map((location) => location.uri),
          clipboard,
        );
        if (request !== clipboardRequest) return;
        if (content !== undefined) remember(content);
        await update({ clipboard: content, clipboardRefused: false, fileName: '' });
      } catch {
        if (!quiet && request === clipboardRequest) await update({ clipboardRefused: true });
      }
    },
    /** Takes the clipboard as the transform's input. */
    async inputFromClipboard(clipboard?: Clipboard): Promise<void> {
      try {
        const content = await readClipboardContent(undefined, clipboard);
        if (content?.kind === 'text') await update({ input: content, clipboardRefused: false });
        if (content?.kind === 'image')
          await update({
            input: { kind: 'file', name: t('tools', 'clipboard'), bytes: content.bytes },
            clipboardRefused: false,
          });
      } catch {
        await update({ clipboardRefused: true });
      }
    },
    save: (): Promise<SaveResult | undefined> => once(saveOutput),
    saveNote: (): Promise<SaveResult | undefined> => once(saveClipboardNote),
  };

  async function saveOutput(): Promise<SaveResult | undefined> {
    const content = saveable(state);
    if (content === undefined) return undefined;
    const name = state.fileName.trim() || content.suggestedName;
    try {
      await client.createFileWithContent(childLocation(folder, name), base64Encode(content.bytes));
      return { saved: name };
    } catch (error) {
      return failure(error);
    }
  }

  /** Saves the clipboard as a new note; an image goes beside it, with the note showing it. */
  async function saveClipboardNote(): Promise<SaveResult | undefined> {
    const content = state.clipboard;
    if (content === undefined || content.kind === 'files') return undefined;
    try {
      const { root, rootExists } = await client.getNotesSetup();
      if (root === undefined || root === null || !rootExists) return { problem: 'noNotesFolder' };
      const stem = `clipboard-${stamp(options.now?.() ?? new Date())}`;
      let text = content.kind === 'text' ? content.text : '';
      if (content.kind === 'image') {
        const image = `${stem}.${EXTENSIONS[content.mime] ?? 'img'}`;
        await client.createFileWithContent(childLocation(root, image), base64Encode(content.bytes));
        text = `![](${image})\n`;
      }
      await client.createFileWithContent(
        childLocation(root, `${stem}.md`),
        base64Encode(utf8.encode(text)),
      );
      return { saved: `${stem}.md` };
    } catch (error) {
      return failure(error);
    }
  }
}

export type ToolsController = ReturnType<typeof createToolsController>;
