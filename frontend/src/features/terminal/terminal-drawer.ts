import {
  applyEntry,
  composerMenu,
  type MenuEntry,
  type MenuTrigger,
  matchingEntries,
  movedIndex,
  triggerAt,
  typedInFull,
} from '../composer/composer-menu';
import '@xterm/xterm/css/xterm.css';

import { FitAddon } from '@xterm/addon-fit';
import { type IDecoration, type IMarker, Terminal } from '@xterm/xterm';
import m, { type FactoryComponent } from 'mithril';
import type {
  TerminalAgentFilesClient,
  TerminalClient,
} from '../../api/client/file-manager-client';
import {
  arrowBackUpIcon,
  copyIcon,
  cornerDownLeftIcon,
  helpIcon,
  refreshIcon,
  sparklesIcon,
  wrenchIcon,
} from '../../components/tabler-icons';
import { t } from '../../i18n';
import type {
  AgentPermissionMode,
  DraftNoteRequest,
  FileApproval,
  FileApprovalDecision,
  LlmProfile,
  LlmRoleAssignment,
  Location,
  NoteProposal,
  ThinkingEffort,
} from '../../models';
import { isThinkingEffort } from '../../models/llm-profile';
import type { TerminalShellIntegration } from '../../models/settings';
import { handleTextareaLineKey } from '../../utilities/textarea-line-key';
import { chatModelName } from '../chat/chat-model-name';
import { approvalBody, approvalQuestion } from '../file-approval/file-approval-card';
import { proposalButtons } from '../file-approval/rule-proposal';
import { parsePermissionMode, permissionModeLabel } from '../settings/agent-permission-mode';
import { thinkingLabel } from '../settings/llm-role-management';
import {
  createAnswerStream,
  diffAnsi,
  infoAnsi,
  noticeAnsi,
  questionAnsi,
  renderAnswerAnsi,
  stepsAnsi,
} from './answer-ansi';
import { type BlockTracker, type CommandBlock, createBlockTracker } from './block-tracker';
import {
  type CommandEffects,
  effectsOf,
  isReadOnlyScriptCommand,
  scriptReadsOnly,
} from './command-effects';
import { type CommandSite, type DangerKind, dangerOf } from './dangerous-command';
import { permissionsOutput, type TerminalPermissions } from './permissions-command';
import {
  caretOnFirstLine,
  caretOnLastLine,
  completed,
  composerLine,
  composerOpening,
  promptIsEmpty,
} from './question-composer';
import { isReadOnlyCommand } from './read-only-command';
import { rememberOutput, type TerminalRemember } from './remember-command';
import { highlightShell } from './shell-highlight';
import { parseShellMark } from './shell-integration';
import {
  completeSlash,
  type ModelChoice,
  modelChoices,
  modelLines,
  parseSlash,
  pickModel,
  SLASH_COMMANDS,
  type SlashCommandName,
  slashNames,
  typedSlash,
} from './slash-commands';
import {
  assistContext,
  type ContextChip,
  cleanCommand,
  commandFromAnswer,
  completeMention,
  completeMentionInTree,
  contextChips,
  EXPLAIN_REQUEST,
  effectiveRemoved,
  FIX_REQUEST,
  parseMentions,
  type RemovableChipId,
  type TerminalAssistContext,
  type TerminalAssistEvent,
  type TerminalAssistReply,
  type TerminalAssistSource,
  type TerminalCommandDetails,
  type TerminalSavedSession,
  type TerminalToolResult,
  transcriptTail,
} from './terminal-assist';
import { absolutePathOf, cdCommand, fileUriOfPath } from './terminal-paths';
import {
  applyTypedInput,
  EMPTY_INPUT,
  suggestionRemainder,
  type TypedInput,
  wordBackspaces,
} from './typed-input';

/** What the file manager shows beside the terminal; the assistant may be told about it. */
export interface TerminalPaneContext {
  /** Names in the active pane's folder; folders end in `/`. */
  readonly listing: readonly string[];
  /** Names selected in the active pane. */
  readonly selected: readonly string[];
  /** The other pane's folder, as a location URI. */
  readonly otherFolder?: string | undefined;
}

export interface TerminalDrawerAttrs {
  readonly open: boolean;
  /** Composite `paneId:tabId` key the terminal is bound to; a tab keeps its terminal across
   * folder navigation and only loses it when the tab itself closes. */
  readonly tabKey: string | undefined;
  readonly location: Location | undefined;
  readonly client: TerminalClient;
  /** The agent file-approval and checkpoint calls shared with the chat (`SemanticClient`). */
  readonly agentFiles?: TerminalAgentFilesClient;
  readonly onResize?: (height: number) => void;
  readonly onToggle: () => void;
  readonly onSwitchPane?: () => void;
  readonly onCycleTab?: (direction: 1 | -1) => void;
  readonly onFocusFolder?: () => void;
  readonly registerFocus?: (focus: () => boolean) => void;
  /** Lets the owner tear down a specific tab's terminal when that tab closes. */
  readonly registerDisposeTab?: (dispose: (tabKey: string) => void) => void;
  /** The active pane's listing and selection, read when the person asks the assistant (0336). */
  readonly paneContext?: () => TerminalPaneContext;
  /** The names in a folder (folders end with `/`), for `@name` completion in the terminal's folder. */
  /** Whether the terminal and the active pane keep to the same folder. */
  readonly followPane?: boolean;
  /** Whether a strictly read-only command the assistant proposes runs without asking. */
  readonly autoRunReadOnly?: boolean;
  /** Whether the assistant may offer to create files after approval (task 0338). */
  readonly allowFileWrites?: boolean;
  /** Whether the assistant may read public web pages (task 0363); `/web off` overrides it. */
  readonly allowWeb?: boolean;
  /** The person's home folder (local), so auto-approve can tell when a command reaches it. */
  readonly homeDirectory?: string | undefined;
  /** The terminal's shell on `host` (see `terminalHost`) moved to this absolute folder; the pane follows. */
  readonly onFollowFolder?: (host: string, path: string) => void;
  readonly listFolder?: (location: Location) => Promise<readonly string[]>;
  /** Whether the assistant is on (the Terminal setting); off leaves `#` to the shell (0336). */
  readonly assistantEnabled?: boolean;
  /** The person's choice for command-block shell integration (task 0333). */
  readonly shellIntegration?: TerminalShellIntegration;
  /** Hands the owner a way to type text at this drawer's active prompt (task 0333). */
  readonly registerInsert?: (insert: (text: string, host: string) => boolean) => void;
  /** The active workspace; its semantic consent lets the assistant search the notes index. */
  readonly workspaceId?: string | undefined;
  /** Hands the owner a way to save the active tab's session as a note (task 0337). */
  readonly registerSaveAsNote?: (save: () => boolean) => void;
  /** Turns the session into a draft note for review (task 0337). */
  readonly onSaveAsNote?: (request: DraftNoteRequest) => void;
  /** A note the assistant proposed, for review (task 0337). */
  readonly onNoteProposal?: (proposal: NoteProposal) => void;
  /** Saves the choice; `undefined` hides the consent prompt. */
  readonly onShellIntegrationChoice?: (choice: 'enabled' | 'disabled') => Promise<void>;
  /** The chat models `/model` lists and switches between (task 0343). */
  readonly models?: TerminalModels;
  /** The saved permission rules `/permissions` lists and edits (task 0409). */
  readonly permissions?: TerminalPermissions;
  /** Stores the lesson `/remember <words>` is given (task 0410). */
  readonly remember?: TerminalRemember;
}

/** What `/model` needs from the owner: the saved endpoints and a way to switch the chat role. */
export interface TerminalModels {
  readonly list: () => Promise<{
    readonly profiles: readonly LlmProfile[];
    readonly chat: LlmRoleAssignment | null | undefined;
  }>;
  /** The models an endpoint reports; may be empty. */
  readonly discover: (profileId: string) => Promise<readonly string[]>;
  readonly select: (choice: ModelChoice) => Promise<void>;
}

/** A listing kept for completion until something may have changed it. */
interface CompletionCache {
  readonly root: string;
  readonly names: readonly string[];
  stale: boolean;
}

/** A skill offered by `/`: its name and what it is for. */
interface SkillListing {
  readonly name: string;
  readonly description: string;
}

/** The skills read for `/` completion in one root. */
interface SkillCache {
  readonly root: string;
  readonly skills: readonly SkillListing[];
  stale: boolean;
}

/**
 * The machine a location's shell runs on: `local`, or `sftp://<connection-id>` for one SSH
 * connection. A tab keeps its terminal across folder navigation, but not across hosts.
 */
export function terminalHost(location: Location): string {
  const match = /^sftp:\/\/[^/]+/.exec(location.uri);
  return match?.[0] ?? 'local';
}

/** What `/help` says about each command. */
function slashHelp(command: SlashCommandName): string {
  switch (command) {
    case 'new':
      return t('terminal', 'slashHelpNew');
    case 'clear':
      return t('terminal', 'slashHelpClear');
    case 'compact':
      return t('terminal', 'slashHelpCompact');
    case 'model':
      return t('terminal', 'slashHelpModel');
    case 'auto':
      return t('terminal', 'slashHelpAuto');
    case 'resume':
      return t('terminal', 'slashHelpResume');
    case 'fork':
      return t('terminal', 'slashHelpFork');
    case 'rewind':
      return t('terminal', 'slashHelpRewind');
    case 'effort':
      return t('terminal', 'slashHelpEffort');
    case 'permissions':
      return t('terminal', 'slashHelpPermissions');
    case 'remember':
      return t('terminal', 'slashHelpRemember');
    case 'mode':
      return t('terminal', 'slashHelpMode');
    case 'web':
      return t('terminal', 'slashHelpWeb');
    case 'help':
      return t('terminal', 'slashHelpHelp');
  }
}

/** The native path of a `file://` or `sftp://` folder URI; `undefined` for anything else. */
export function nativeFolder(uri: string): string | undefined {
  const match = /^(?:file|sftp):\/\/[^/]*(\/[^?#]*)/.exec(uri);
  if (match === null) return undefined;
  let path: string;
  try {
    path = decodeURIComponent(match[1] ?? '/');
  } catch {
    return undefined;
  }
  // `file:///C:/Users` is the Windows path `C:/Users`.
  return /^\/[A-Za-z]:/.test(path) ? path.slice(1) : path;
}

/** A command longer than this is folded below its explanation. */
const LONG_COMMAND_CHARS = 120;

/** What Procyon found a command does, one line per kind of effect (task 0364). */
export function effectLines(effects: CommandEffects): string[] {
  if (!effects.readable) return [t('terminal', 'effectsUnreadable')];
  const lines: string[] = [];
  if (effects.programs.length > 0) {
    lines.push(t('terminal', 'effectsRuns', { programs: effects.programs.join(', ') }));
  }
  if (effects.privilege) lines.push(t('terminal', 'effectsPrivilege'));
  if (effects.deletes.length > 0) {
    lines.push(t('terminal', 'effectsDeletes', { paths: effects.deletes.join(', ') }));
  }
  if (effects.writes.length > 0) {
    lines.push(t('terminal', 'effectsWrites', { paths: effects.writes.join(', ') }));
  }
  if (effects.network) lines.push(t('terminal', 'effectsNetwork'));
  for (const script of effects.scripts) {
    const name =
      script.path === undefined
        ? t('terminal', 'scriptInline', {
            language: script.language === 'python' ? 'Python' : 'Node',
          })
        : script.path;
    if (scriptReadsOnly(script)) {
      lines.push(t('terminal', 'scriptReadOnly', { name }));
      continue;
    }
    const parts: string[] = [];
    if (!script.known) parts.push(t('terminal', 'scriptUnknown'));
    if (script.dynamicCode) parts.push(t('terminal', 'scriptDynamic'));
    if (script.deletes) parts.push(t('terminal', 'scriptDeletes'));
    if (script.writes) parts.push(t('terminal', 'scriptWrites'));
    if (script.network) parts.push(t('terminal', 'scriptNetwork'));
    if (script.subprocess) parts.push(t('terminal', 'scriptSubprocess'));
    if (script.outsideFolder) parts.push(t('terminal', 'scriptOutside'));
    if (script.modules.length > 0) {
      parts.push(t('terminal', 'scriptModules', { modules: script.modules.join(', ') }));
    }
    lines.push(t('terminal', 'scriptEffects', { name, effects: parts.join('; ') }));
  }
  if (
    effects.deletes.length === 0 &&
    effects.writes.length === 0 &&
    !effects.network &&
    !effects.privilege &&
    effects.scripts.length === 0
  ) {
    lines.push(t('terminal', 'effectsNone'));
  }
  return lines;
}

/** Why a command still asks in auto-approve mode, in words. */
function dangerText(kind: DangerKind): string {
  switch (kind) {
    case 'home':
      return t('terminal', 'dangerHome');
    case 'system':
      return t('terminal', 'dangerSystem');
    case 'workingFolder':
      return t('terminal', 'dangerWorkingFolder');
    case 'unresolved':
      return t('terminal', 'dangerUnresolved');
    case 'disk':
      return t('terminal', 'dangerDisk');
    case 'privilege':
      return t('terminal', 'dangerPrivilege');
    case 'power':
      return t('terminal', 'dangerPower');
    case 'remoteScript':
      return t('terminal', 'dangerRemoteScript');
    case 'forkBomb':
      return t('terminal', 'dangerForkBomb');
    case 'unparsed':
      return t('terminal', 'dangerUnparsed');
  }
}

const IS_MAC = typeof navigator !== 'undefined' && /Mac/i.test(navigator.userAgent);
const IS_WINDOWS = typeof navigator !== 'undefined' && /Windows/i.test(navigator.userAgent);

/**
 * The label of an assistant chord for a letter: `Ctrl+Shift+E`, or `⌘⇧E` on a Mac, where Cmd+Shift
 * works as well as the physical Control key (Control stays as it is for the shell's own use).
 */
function chordLabel(letter: string): string {
  return IS_MAC ? `⌘⇧${letter}` : `Ctrl+Shift+${letter}`;
}

/** Most command blocks kept per terminal; older blocks lose their markers and actions. */
const MAX_BLOCKS = 200;
/** Most commands remembered for suggestions in one terminal session. */
const MAX_HISTORY = 500;

type LiveTerminal = {
  readonly key: string;
  readonly host: string;
  readonly terminal: Terminal;
  readonly fit: FitAddon;
  readonly surface: HTMLElement;
  readonly blocks: BlockTracker<IMarker>;
  readonly decorations: Map<number, IDecoration>;
  sessionId?: string | undefined;
  opening?: Promise<void> | undefined;
  /** Identifies the session being opened; events and ids from any other open are ignored. */
  openToken?: object | undefined;
  /** What the person has typed on the current shell line. */
  typed: TypedInput;
  /** The folder the pane and the shell were last known to share; see `followPane`. */
  folder: string | undefined;
  /** Last working directory reported by the shell, independent of pane navigation. */
  shellDirectory: string | undefined;
  /** Commands run in this session, oldest first, for suggestions. */
  history: string[];
  /** The local shell's own history, oldest first, behind this terminal's commands (task 0333). */
  shellHistory: string[];
  /** The `#` questions asked in this tab, oldest first, for Up/Down recall. */
  questions: string[];
  /** The question shown by recall (an index into `questions`), `undefined` when not recalling. */
  recallIndex: number | undefined;
  /** What was typed before recall started, brought back by Down past the newest question. */
  recallDraft: string;
  /** The command the person just ran; becomes the next block's command. */
  pendingCommand: string;
  /** Whether the shell is waiting for input (true before any shell mark is seen). */
  atPrompt: boolean;
  /** Whether the shell reports command marks; without them the terminal shows setup help. */
  markSeen: boolean;
  /** The rest of the suggested command, when one matches what is typed. */
  suggestion: string | undefined;
  /**
   * Identifies this tab's assistant conversation in the host (task 0336). A new conversation
   * (`/new`, `/clear`, `/resume`, `/fork`) gets a new id, so the saved one stays as it was.
   */
  assistSession: string;
  /** Context parts the person removed with a chip; they stay removed for this tab. */
  readonly removedChips: Set<RemovableChipId>;
  /** Called with the block of the command the assistant started once it finishes. */
  awaiting: ((block: CommandBlock<IMarker>) => void) | undefined;
  /** Whether this tab has an assistant conversation, which keeps the assistant bar visible. */
  assistActive: boolean;
  /** Keys typed while the assistant is answering; sent to the shell once its prompt is back. */
  held: string[];
  /** Counts requests, so the answer to a dismissed one is dropped. */
  requestId: number;
  /** A half-typed command set aside while the assistant answers, put back afterwards. */
  restoreLine: TypedInput | undefined;
  /** Pills the person has switched themselves, so the large-folder default no longer applies. */
  readonly touchedChips: Set<RemovableChipId>;
  /** Whether the shell is ready for input. Keys typed earlier wait, or they would be echoed twice. */
  ready: boolean;
  /** Keys typed before the shell was ready. */
  pendingInput: string[];
  readyTimer: ReturnType<typeof setTimeout> | undefined;
  /** The session's trusted root: the folder of its first question or of `/new` (task 0343). */
  assistRoot: Location | undefined;
  /** The paths under the root, for `@` completion. */
  fileCache: CompletionCache | undefined;
  /** The skills for `/` completion. */
  skillCache: SkillCache | undefined;
  /** The "/" and "@" menu: the highlighted entry, whether Escape closed it, and the caret. */
  composerMenuIndex: number;
  composerMenuDismissed: boolean;
  composerCaret: number;
  /** The listing being read for `@` completion, shared by a prefetch and a Tab that follows. */
  fileLoad:
    | {
        readonly root: string;
        readonly token: object;
        readonly files: Promise<readonly string[]>;
      }
    | undefined;
  /** The models `/model` listed last, so `/model 2` picks from what was shown. */
  models: readonly ModelChoice[];
  /** The sessions `/resume` listed last, so `/resume 2` picks from what was shown. */
  savedSessions: readonly TerminalSavedSession[];
  /** The question in the chat input; `undefined` while the input is closed. */
  composer: string | undefined;
  /** Moves focus into the chat input when it is next drawn. */
  composerFocus: boolean;
  /** A question sent while the assistant was answering; asked once the answer is done. */
  queued: string | undefined;
  /**
   * Messages sent to the running request (task 0355), oldest first, until the model reads them.
   * What it never read is asked as the next question.
   */
  steering: string[];
  /**
   * Auto-approve mode (task 0356, `/auto`): commands run without asking unless they are very
   * dangerous, and files and edits are approved. Lasts while the tab lives; never saved.
   */
  autoApprove: boolean;
  /** Whether `/web off` turned reading web pages off for this session (task 0363). */
  webOff: boolean;
  /** The session's thinking effort (`/effort`, task 0361); unset uses the chat role's default. */
  thinking: ThinkingEffort | undefined;
  /** The session's permission mode (`/mode`, task 0391); unset uses the settings' default. */
  permissionMode: AgentPermissionMode | undefined;
};

export interface TerminalKeyHandlers {
  readonly onToggle: () => void;
  readonly onSwitchPane?: () => void;
  readonly onCycleTab?: (direction: 1 | -1) => void;
  readonly onFocusFolder?: () => void;
  /** Accepts the shown suggestion. Returns whether one was accepted. */
  readonly onAcceptSuggestion?: () => boolean;
  /** The assistant's and block keys (Enter, Ctrl+E, Ctrl+C, ...). Returns whether it used the key. */
  readonly onAssistantKey?: (event: KeyboardEvent) => boolean;
  /** Sends line-editing bytes (word and line jumps and deletes) to the shell. */
  readonly onShellInput?: (data: string) => void;
  /** Copies the terminal selection. Returns whether there was one, so Ctrl+C can still interrupt. */
  readonly onCopySelection?: () => boolean;
  /** Pastes the clipboard (Ctrl+V, Ctrl+Shift+V, Shift+Insert on Windows and Linux). */
  readonly onPaste?: () => void;
}

/**
 * The shell bytes for the line-editing chords xterm.js does not send by itself, so word and line
 * jumps and deletes behave as in a native terminal: Option/Ctrl+Left/Right move by word,
 * Cmd+Left/Right go to the start/end of the line, Option/Ctrl+Backspace delete the word before the
 * cursor, Cmd+Backspace deletes to the start of the line, Option+Delete the word after it and
 * Cmd+Delete to the end of the line. On Windows, Ctrl+Backspace/Delete send the sequences ConPTY maps
 * back to those keys, which PowerShell binds to its word deletes. `undefined` for every other key.
 */
export function lineEditSequence(
  event: KeyboardEvent,
  windows: boolean = IS_WINDOWS,
): string | undefined {
  if (event.shiftKey) return undefined;
  const word = (event.altKey || event.ctrlKey) && !event.metaKey;
  const line = event.metaKey && !event.altKey && !event.ctrlKey;
  if (!word && !line) return undefined;
  switch (event.key) {
    case 'ArrowLeft':
      return word ? '\x1bb' : '\x01';
    case 'ArrowRight':
      return word ? '\x1bf' : '\x05';
    case 'Backspace':
      // Windows shells (ConPTY) read 0x08 as Ctrl+Backspace; Unix shells want ^W / ESC DEL.
      if (windows && event.ctrlKey) return '\x08';
      return word ? (event.ctrlKey ? '\x17' : '\x1b\x7f') : '\x15';
    case 'Delete':
      // Likewise the xterm Ctrl+Delete sequence on Windows; Unix shells want ESC d.
      if (windows && event.ctrlKey) return '\x1b[3;5~';
      return word ? '\x1bd' : '\x0b';
    default:
      return undefined;
  }
}

/**
 * Whether the key is a paste chord on a platform where xterm.js would send it to the shell as a
 * control byte (Ctrl+V is 0x16) instead of pasting: Ctrl+V and Ctrl+Shift+V on Windows and Linux,
 * and Shift+Insert. macOS pastes with Cmd+V, which xterm already leaves to the browser.
 */
export function isPasteChord(event: KeyboardEvent): boolean {
  if (event.altKey || event.metaKey) return false;
  if (event.shiftKey && !event.ctrlKey) return event.key === 'Insert';
  return event.ctrlKey && event.key.toLowerCase() === 'v';
}

/** Ctrl+C and Ctrl+Shift+C: copy when text is selected (Windows/Linux terminal convention). */
export function isCopyChord(event: KeyboardEvent): boolean {
  return event.ctrlKey && !event.altKey && !event.metaKey && event.key.toLowerCase() === 'c';
}

/**
 * Returns file-manager navigation chords to the application while xterm owns DOM focus.
 *
 * Plain Tab / Shift+Tab are deliberately left alone (`return true`) so xterm forwards them
 * to the PTY for shell auto-completion. Pane/tab navigation instead requires a modifier
 * (Ctrl+Tab to cycle tabs, Alt+Tab to switch panes) so it never steals the shell's Tab key.
 * Right arrow accepts a shown suggestion and is otherwise left to the shell.
 */
export function handleTerminalKeyEvent(
  event: KeyboardEvent,
  handlers: TerminalKeyHandlers,
): boolean {
  const bareModifiers = !event.altKey && !event.metaKey && !event.shiftKey;
  const toggleKey =
    bareModifiers &&
    ((!event.ctrlKey && (event.key === 'F12' || event.code === 'F12')) ||
      (event.ctrlKey && (event.key === '`' || event.code === 'Backquote')));
  if (event.type !== 'keydown') return true;
  if (handlers.onAssistantKey?.(event) === true) {
    event.preventDefault();
    event.stopPropagation();
    return false;
  }
  // Not cancelled: handing the key back to the browser (xterm ignores it) lets its native paste
  // event run, which xterm turns into a (bracketed) paste - no clipboard-read permission needed.
  if (isPasteChord(event)) {
    // Read the clipboard ourselves where the host supports it: on Windows the native paste event
    // never reached the shell. Without a handler the browser's own paste still runs.
    if (handlers.onPaste !== undefined) {
      event.preventDefault();
      event.stopPropagation();
      handlers.onPaste();
    }
    return false;
  }
  if (isCopyChord(event) && handlers.onCopySelection?.() === true) {
    event.preventDefault();
    event.stopPropagation();
    return false;
  }
  if (bareModifiers && !event.ctrlKey && event.key === 'ArrowRight') {
    if (handlers.onAcceptSuggestion?.() === true) {
      event.preventDefault();
      event.stopPropagation();
      return false;
    }
  }
  const edit = lineEditSequence(event);
  if (edit !== undefined && handlers.onShellInput !== undefined) {
    handlers.onShellInput(edit);
    event.preventDefault();
    event.stopPropagation();
    return false;
  }
  const tabKey = event.key === 'Tab' || event.code === 'Tab';
  const navTabKey = tabKey && !event.metaKey && (event.ctrlKey || event.altKey);
  const handled = toggleKey || navTabKey;
  if (!handled) return true;
  event.preventDefault();
  event.stopPropagation();
  if (toggleKey) handlers.onToggle();
  else if (navTabKey) {
    if (event.ctrlKey) handlers.onCycleTab?.(event.shiftKey ? -1 : 1);
    else if (event.shiftKey) handlers.onFocusFolder?.();
    else handlers.onSwitchPane?.();
  }
  return false;
}

const ANSI_COLORS = [
  ['red', '--fm-error'],
  ['green', '--fm-success'],
  ['yellow', '--fm-warning'],
  ['blue', '--fm-accent'],
] as const;

/**
 * Theme-aware ANSI colours so `ls --color`, git, compiler output and shell-side syntax
 * highlighters (zsh-syntax-highlighting, fish) stay legible in both light and dark themes.
 * Colours come from the app's semantic tokens; anything unresolved falls back to xterm's default.
 */
export function ansiPalette(style: CSSStyleDeclaration): Record<string, string> {
  const palette: Record<string, string> = {};
  for (const [name, token] of ANSI_COLORS) {
    const value = style.getPropertyValue(token).trim();
    if (value === '') continue;
    palette[name] = value;
    palette[`bright${name[0]?.toUpperCase()}${name.slice(1)}`] = value;
  }
  const muted = style.getPropertyValue('--fm-text-muted').trim();
  if (muted !== '') palette.brightBlack = muted;
  return palette;
}

/** Shows one location-owned terminal surface without confusing it with the shared drawer host. */
export function showTerminalSurface(host: HTMLElement, surface: HTMLElement): void {
  if (host.childElementCount !== 1 || host.firstElementChild !== surface) {
    host.replaceChildren(surface);
  }
}

/** The text of one terminal line range, as plain text. */
function linesText(terminal: Terminal, first: number, end: number): string[] {
  const buffer = terminal.buffer.active;
  const lines: string[] = [];
  for (let row = Math.max(0, first); row < end && row < buffer.length; row += 1) {
    lines.push(buffer.getLine(row)?.translateToString(true) ?? '');
  }
  return lines;
}

/** The newest visible output of a terminal, for when the shell reports no command blocks. */
function scrollbackTranscript(live: LiveTerminal): string {
  return transcriptTail(linesText(live.terminal, 0, live.terminal.buffer.active.length));
}

/** The text of the terminal's cursor line (the line being edited), without its prompt-free trailing blanks. */
function cursorLine(terminal: Terminal): string {
  const buffer = terminal.buffer.active;
  let row = buffer.baseY + buffer.cursorY;
  let text = buffer.getLine(row)?.translateToString(true) ?? '';
  // A long line wraps onto several rows; the whole logical line is the input.
  while (buffer.getLine(row)?.isWrapped === true && row > 0) {
    row -= 1;
    text = (buffer.getLine(row)?.translateToString(false) ?? '') + text;
  }
  return text;
}

/**
 * The question on the line being submitted, if it is one (`#` at the start of the line, or after
 * the prompt's last character). The tracked input is used when it is known; otherwise, after
 * editing keys such as arrows, the line as shown on screen is read. Returns `undefined` when the
 * line is not a question; `''` for a bare `#`.
 */
export function questionAtPrompt(typed: TypedInput, line: string): string | undefined {
  if (typed.known && typed.text.startsWith('#')) return typed.text.slice(1).trim();
  const match = /(?:^|[%$>❯»]\s+)#\s*(.*)$/.exec(line.trimEnd());
  return match === null ? undefined : (match[1] ?? '').trim();
}

/** The terminal's folder as a path, for the header: `/C:/Users` reads as `C:/Users` on Windows. */
export function folderLabel(location: Location): string {
  const path = absolutePathOf(location.uri) ?? location.uri;
  return /^\/[A-Za-z]:/.test(path) ? path.slice(1) : path;
}

/** Shell text as coloured spans, so commands, options and strings stand apart in the overlay. */
function highlightedShell(text: string): m.Children {
  return highlightShell(text).map((token) =>
    token.kind === 'plain' ? token.text : m(`span.fm-shell-${token.kind}`, token.text),
  );
}

/** Maps a failure from the desktop host to the message the person sees. */
function assistFailureText(reason: string): string {
  switch (reason) {
    case 'roleNotAssigned':
      return t('terminal', 'assistRoleNotAssigned');
    case 'consentRequired':
      return t('terminal', 'assistConsentRequired');
    case 'empty':
      return t('terminal', 'assistEmpty');
    case 'noOutput':
      return t('terminal', 'assistNoOutput');
    case 'timeout':
      return t('terminal', 'assistTimeout');
    case 'replyCutOff':
      return t('chat', 'replyCutOff');
    default:
      return t('terminal', 'assistFailed');
  }
}

interface CommandSummary {
  readonly description?: string;
  readonly describing?: boolean;
}

/**
 * What the assistant bar shows for one tab besides the pills: a question being answered, a
 * command to insert, a command waiting for approval, or an approved command that is running. The
 * conversation itself is written into the terminal.
 */
type AssistPanel =
  | {
      readonly status: 'busy';
      readonly tabKey: string;
      /** What a long tool call is doing now, shown in place of "Thinking". */
      readonly progress?: string | undefined;
    }
  | (CommandSummary & {
      readonly status: 'suggest';
      readonly tabKey: string;
      readonly command: string;
    })
  | (CommandSummary & {
      readonly status: 'approve';
      readonly tabKey: string;
      readonly command: string;
      /** Why the command asks although auto-approve is on. */
      readonly danger?: DangerKind;
      /** The model's explanation and the scripts it runs (task 0364). */
      readonly details?: TerminalCommandDetails;
      /** What Procyon found the command does. */
      readonly effects?: CommandEffects;
    })
  | { readonly status: 'running'; readonly tabKey: string; readonly command: string }
  | {
      /** A file change waits for the person while the request is still running (task 0371). */
      readonly status: 'file';
      readonly tabKey: string;
      readonly approval: FileApproval;
    };

/** A bottom drawer whose xterm instances remain mounted and keyed by backing location. */
export const TerminalDrawer: FactoryComponent<TerminalDrawerAttrs> = () => {
  const terminals = new Map<string, LiveTerminal>();
  let observer: ResizeObserver | undefined;
  let currentAttrs: TerminalDrawerAttrs | undefined;
  let panel: AssistPanel | undefined;
  /** The command being edited with Ctrl+E before it is inserted; `undefined` when not editing. */
  let editing: string | undefined;
  /** Whether the assistant help dialog is open. */
  let helpOpen = false;
  /** Whether the pills are unfolded while the bar is too narrow to show them in a row. */
  let contextOpen = false;
  /** The tooltip being shown, and the timer that will show it. Drawn by the drawer itself: the
   * webview shows no native tooltip for these buttons. */
  let tip:
    | { readonly text: string; readonly x: number; readonly y: number; readonly place: TipPlace }
    | undefined;
  let tipTimer: ReturnType<typeof setTimeout> | undefined;

  type TipPlace = 'above-left' | 'below-right';

  function hideTip(): void {
    clearTimeout(tipTimer);
    tipTimer = undefined;
    if (tip !== undefined) {
      tip = undefined;
      m.redraw();
    }
  }

  /** Mouse and keyboard-focus handlers that show `text()` near the element after a short delay. */
  function tooltipEvents(text: () => string, place: TipPlace) {
    const show = (event: Event) => {
      const element = event.currentTarget as HTMLElement;
      clearTimeout(tipTimer);
      tipTimer = setTimeout(() => {
        const box = element.getBoundingClientRect();
        tip = {
          text: text(),
          x: place === 'above-left' ? box.left : box.right,
          y: place === 'above-left' ? box.top : box.bottom,
          place,
        };
        m.redraw();
      }, 500);
    };
    return {
      onmouseenter: show,
      onfocus: show,
      onmouseleave: hideTip,
      onblur: hideTip,
      onmousedown: hideTip,
    };
  }

  /** The parts left out of the next question: removed pills and, for a large folder, the listing. */
  const removedFor = (live: LiveTerminal, source: TerminalAssistSource) =>
    effectiveRemoved(source, live.removedChips, live.touchedChips);

  /**
   * The shell can take input. Keys typed before that wait: the terminal would echo them once
   * before the shell starts and the shell would show them again at its prompt.
   */
  function markReady(live: LiveTerminal): void {
    if (live.ready) return;
    clearTimeout(live.readyTimer);
    if (live.sessionId === undefined) {
      live.readyTimer = setTimeout(() => markReady(live), 50);
      return;
    }
    live.ready = true;
    live.readyTimer = undefined;
    for (const data of live.pendingInput.splice(0)) onTypedData(live, data);
  }

  /** Waits `delay` ms for the shell's prompt mark, then treats the shell as ready regardless. */
  function armReady(live: LiveTerminal, delay: number): void {
    if (live.ready) return;
    clearTimeout(live.readyTimer);
    live.readyTimer = setTimeout(() => markReady(live), delay);
  }

  const assistantOn = (): boolean => currentAttrs?.assistantEnabled !== false;

  const isBusy = (live: LiveTerminal): boolean =>
    panel?.status === 'busy' && panel.tabKey === live.key;

  /** What the assistant could be told about this tab, up to a block when asked about an old one. */
  function assistSource(
    live: LiveTerminal,
    upTo?: CommandBlock<IMarker>,
    scrollback = false,
  ): TerminalAssistSource {
    const pane = currentAttrs?.paneContext?.();
    const finished = live.blocks.blocks;
    const included = upTo === undefined ? finished : finished.slice(0, finished.indexOf(upTo) + 1);
    const blocks = included.map((block) => ({
      command: block.reportedCommand ?? block.command,
      exitCode: block.exitCode,
      output: blockOutput(live, block),
    }));
    // Without command blocks the visible output stands in for the last command.
    const visible = scrollback && blocks.length === 0 ? scrollbackTranscript(live) : '';
    return {
      listing:
        live.shellDirectory === undefined ||
        live.shellDirectory === currentAttrs?.location?.uri.replace(/\/$/, '')
          ? (pane?.listing ?? [])
          : [],
      selected: pane?.selected ?? [],
      otherFolder: pane?.otherFolder,
      blocks:
        visible === '' ? blocks : [{ command: '(visible output)', exitCode: 0, output: visible }],
    };
  }

  /**
   * Asks the session a question. The question is written into the terminal, in place of the
   * prompt line, and the answer follows it when it arrives. Typing is held until then.
   */
  function askAssistant(
    live: LiveTerminal,
    question: string,
    options: {
      readonly upTo?: CommandBlock<IMarker>;
      readonly scrollback?: boolean;
      /** What to show as the question; defaults to the question itself. */
      readonly display?: string;
      /** Set a half-typed command aside and put it back after the answer. */
      readonly keepTypedLine?: boolean;
      /** A skill invoked with `/name` (task 0343). */
      readonly skill?: string;
    } = {},
  ): void {
    if (isBusy(live)) return;
    live.assistActive = true;
    if (currentAttrs?.location !== undefined) {
      // The tools' boundary holds while the shell stays inside it; a `cd` out of it moves it.
      const here = currentRoot(live, currentAttrs.location);
      if (live.assistRoot === undefined || !isWithin(here.uri, live.assistRoot.uri)) {
        live.assistRoot = here;
      }
    }
    live.held = [];
    if (options.keepTypedLine === true && (live.typed.text !== '' || !live.typed.known)) {
      writeToShell(live, '\x15');
      live.restoreLine = live.typed;
    }
    live.typed = EMPTY_INPUT;
    live.suggestion = undefined;
    live.terminal.write(
      `\r\x1b[2K${questionAnsi(options.display ?? question, live.terminal.cols)}`,
    );
    sendToSession(live, {
      question,
      ...(options.skill === undefined ? {} : { skill: options.skill }),
      context: assistContext(
        assistSource(live, options.upTo, options.scrollback),
        removedFor(live, assistSource(live, options.upTo, options.scrollback)),
        parseMentions(question),
      ),
    });
  }

  /** Sends a question or the result of an approved command to this tab's session. */
  function sendToSession(
    live: LiveTerminal,
    input: {
      readonly question?: string;
      readonly context?: TerminalAssistContext;
      readonly toolResult?: TerminalToolResult;
      readonly skill?: string;
    },
  ): void {
    const attrs = currentAttrs;
    if (attrs?.location === undefined) return;
    live.requestId += 1;
    const token = live.requestId;
    panel = { status: 'busy', tabKey: live.key };
    editing = undefined;
    m.redraw();
    // Lines and steps are written as they arrive; the reply then only says what to offer next.
    const answer = createAnswerStream(live.terminal.cols);
    let streamed = false;
    // Approvals and command results resume with the shell prompt visible. A fresh question
    // already printed its own line break.
    let startBelowPrompt = input.question === undefined;
    const writeOutput = (text: string): void => {
      if (text === '') return;
      live.terminal.write(startBelowPrompt ? `\r\n${text}` : text);
      startBelowPrompt = false;
    };
    const onEvent = (event: TerminalAssistEvent): void => {
      if (token !== live.requestId) return;
      // A report of a long tool call shows in the status line until the next event.
      const progress = event.kind === 'progress' ? event.text : undefined;
      if (panel?.status === 'busy' && panel.tabKey === live.key && panel.progress !== progress) {
        panel = { ...panel, progress };
        m.redraw();
      }
      if (event.kind === 'progress') return;
      if (event.kind === 'approval') {
        // The request waits here until they answer; the answer goes through `decideFileApproval`.
        panel = { status: 'file', tabKey: live.key, approval: event.approval };
        m.redraw();
        return;
      }
      if (event.kind === 'steered') {
        const index = live.steering.indexOf(event.text);
        if (index >= 0) live.steering.splice(index, 1);
        writeOutput(questionAnsi(event.text, live.terminal.cols));
        m.redraw();
        return;
      }
      streamed = true;
      if (event.kind === 'fileChanged') {
        writeOutput(diffAnsi(event.diff));
        return;
      }
      writeOutput(event.kind === 'step' ? stepsAnsi([event.text]) : answer.line(event.text));
    };
    attrs.client
      .assist(
        {
          kind: 'ask',
          transcript: '',
          workingDirectory: live.shellDirectory ?? attrs.location.uri,
          sessionId: live.assistSession,
          ...(attrs.workspaceId === undefined ? {} : { workspaceId: attrs.workspaceId }),
          ...(input.question === undefined ? {} : { request: input.question }),
          ...(input.context === undefined ? {} : { context: input.context }),
          ...(input.toolResult === undefined ? {} : { toolResult: input.toolResult }),
          ...(input.skill === undefined ? {} : { skill: input.skill }),
          ...(live.assistRoot === undefined ? {} : { root: live.assistRoot.uri }),
          allowFileWrites: attrs.allowFileWrites !== false,
          allowWeb: attrs.allowWeb !== false && !live.webOff,
          ...(live.autoApprove ? { autoApprove: true } : {}),
          ...(live.thinking === undefined ? {} : { thinking: live.thinking }),
          ...(live.permissionMode === undefined ? {} : { permissionMode: live.permissionMode }),
        },
        onEvent,
      )
      .then((reply) => {
        // The assistant may have created files or run commands.
        markStale(live);
        presentReply(live, token, reply, streamed, startBelowPrompt);
      })
      .catch((error: unknown) =>
        present(
          live,
          token,
          noticeAnsi(assistFailureText(String(error))),
          undefined,
          undefined,
          startBelowPrompt,
        ),
      )
      .finally(() => m.redraw());
  }

  /** Writes a reply into the terminal; a command in it goes to the bar for the person to act on. */
  function presentReply(
    live: LiveTerminal,
    token: number,
    reply: TerminalAssistReply,
    streamed: boolean,
    startBelowPrompt: boolean,
  ): void {
    // A streamed answer is already in the terminal; only a host that cannot stream gets it now.
    let text = streamed ? '' : stepsAnsi(reply.steps ?? []);
    let next: AssistPanel | undefined;
    if (reply.noteProposal !== undefined && token === live.requestId) {
      text += noticeAnsi(t('notes', 'proposalShown'));
      currentAttrs?.onNoteProposal?.(reply.noteProposal);
    }
    let autoRun: string | undefined;
    if (reply.runCommand !== undefined) {
      const command = cleanCommand(reply.runCommand);
      // A read-only command runs at once, and in auto-approve mode any command that is not very
      // dangerous, unless the person has started typing meanwhile.
      const free = live.markSeen && live.typed.known && live.typed.text === '';
      const site = commandSite(live);
      const danger = live.autoApprove ? dangerOf(command, site) : undefined;
      const scripts = reply.runDetails?.scripts ?? [];
      // A python or node command whose code only reads is as harmless as `ls` (task 0364).
      const readOnly =
        currentAttrs?.autoRunReadOnly !== false &&
        (isReadOnlyCommand(command) || isReadOnlyScriptCommand(command, site, scripts));
      if (free && (readOnly || (live.autoApprove && danger === undefined))) {
        autoRun = command;
      } else {
        next = {
          status: 'approve',
          tabKey: live.key,
          command,
          ...(danger === undefined ? {} : { danger }),
          ...(reply.runDetails === undefined ? {} : { details: reply.runDetails }),
          effects: effectsOf(command, site, scripts),
        };
      }
    } else {
      if (!streamed) text += renderAnswerAnsi(reply.text, live.terminal.cols);
      const command = commandFromAnswer('ask', reply.text);
      if (command !== undefined) {
        next = { status: 'suggest', tabKey: live.key, command: cleanCommand(command) };
      }
    }
    if (next?.status === 'suggest' || next?.status === 'approve') {
      next = { ...next, describing: currentAttrs?.client.assistDescribe !== undefined };
    }
    present(live, token, text, next, autoRun, startBelowPrompt);
    if (next === panel && (next?.status === 'suggest' || next?.status === 'approve')) {
      describeCommand(live, next);
    }
  }

  /** The working and home folders of a tab's shell, as native paths when they are known. */
  function commandSite(live: LiveTerminal): CommandSite {
    const location = currentAttrs?.location;
    const cwd = location === undefined ? undefined : nativeFolder(location.uri);
    const home = live.host === 'local' ? currentAttrs?.homeDirectory : undefined;
    return {
      ...(cwd === undefined ? {} : { cwd }),
      ...(home === undefined ? {} : { home }),
    };
  }

  /** Shows `text` in the terminal, then brings the shell prompt back. Dropped if dismissed. */
  function present(
    live: LiveTerminal,
    token: number,
    text: string,
    next: AssistPanel | undefined,
    thenRun?: string,
    startBelowPrompt = false,
  ): void {
    if (token !== live.requestId) return;
    panel = next;
    const done = () => {
      releasePrompt(live);
      if (thenRun !== undefined && token === live.requestId) runApproved(live, thenRun);
    };
    if (text === '') done();
    else live.terminal.write(`${startBelowPrompt ? '\r\n' : '\r\x1b[2K'}${text}`, done);
  }

  /** Asks the shell for a fresh prompt, puts back a half-typed command, and sends held keys. */
  function releasePrompt(live: LiveTerminal): void {
    writeToShell(live, '\r');
    if (live.restoreLine !== undefined) {
      writeToShell(live, '\x19');
      live.typed = live.restoreLine;
      live.restoreLine = undefined;
    }
    for (const data of live.held.splice(0)) onTypedData(live, data);
    // What the model never read is asked now, before a question that waited for the answer.
    const waiting = [
      ...live.steering.splice(0),
      ...(live.queued === undefined ? [] : [live.queued]),
    ];
    if (waiting.length > 0 && !isBusy(live)) {
      live.queued = undefined;
      submitQuestion(live, waiting.join('\n'));
    } else if (waiting.length > 0) {
      live.queued = waiting.join('\n');
    }
    m.redraw();
  }

  /** Stops waiting for the answer; it is dropped when it arrives. */
  function cancelBusy(live: LiveTerminal): void {
    live.requestId += 1;
    void currentAttrs?.client.assistCancel?.(live.assistSession).catch(() => undefined);
    panel = undefined;
    // Messages and a question waiting for this answer go back into the input instead.
    const waiting = [
      ...live.steering.splice(0),
      ...(live.queued === undefined ? [] : [live.queued]),
    ];
    if (waiting.length > 0) {
      live.composer = waiting.join('\n');
      live.queued = undefined;
    }
    live.terminal.write('\r\x1b[2K', () => releasePrompt(live));
    m.redraw();
  }

  /** Describes the displayed command in a separate model call (task 0364). */
  function describeCommand(
    live: LiveTerminal,
    shown: Extract<AssistPanel, { status: 'suggest' | 'approve' }>,
  ): void {
    const describe = currentAttrs?.client.assistDescribe;
    const folder = live.shellDirectory ?? currentAttrs?.location?.uri;
    if (describe === undefined || folder === undefined) return;
    const update = (description: string | null) => {
      if (panel !== shown) return;
      panel = {
        ...shown,
        describing: false,
        ...(description?.trim() ? { description } : {}),
      };
      m.redraw();
    };
    describe(shown.command, folder).then(update, () => update(null));
  }

  /** Runs the approved command in the terminal; its block goes back to the assistant. */
  function runApproved(live: LiveTerminal, command: string): void {
    // One approval runs one line; a newline or control byte would run more.
    // biome-ignore lint/suspicious/noControlCharactersInRegex: matching control bytes is the point
    if (live.sessionId === undefined || /[\u0000-\u001f\u007f]/.test(command)) return;
    panel = { status: 'running', tabKey: live.key, command };
    const waitForResult = (block: CommandBlock<IMarker>): void => {
      // The next finished block may be something the person typed meanwhile; keep waiting.
      if (block.command !== command) {
        live.awaiting = waitForResult;
        return;
      }
      sendToSession(live, {
        toolResult: {
          command,
          exitCode: block.exitCode,
          output: transcriptTail(blockOutput(live, block).split('\n')),
        },
      });
    };
    live.awaiting = waitForResult;
    live.pendingCommand = command;
    live.history.push(command);
    // Ctrl+U first, so the command never runs appended to something half typed. The leading
    // space keeps it out of the shell's saved history (the shell integration ignores such lines).
    writeToShell(live, `\x15 ${command}\r`);
    m.redraw();
  }

  /**
   * Asks the owner to turn this tab's session into a note: the assistant conversation and the
   * finished commands (or, without command blocks, the visible output). Returns whether there was
   * a terminal to save.
   */
  function saveAsNote(live: LiveTerminal | undefined): boolean {
    const attrs = currentAttrs;
    if (live === undefined || attrs?.location === undefined || attrs.onSaveAsNote === undefined) {
      return false;
    }
    attrs.onSaveAsNote({
      ...(live.assistActive ? { sessionId: live.assistSession } : {}),
      blocks: assistSource(live, undefined, true).blocks ?? [],
      workingDirectory: live.shellDirectory ?? attrs.location.uri,
    });
    return true;
  }

  /** Answers a file change the running request waits for; declining makes the model stop. */
  function answerFile(
    live: LiveTerminal,
    approval: FileApproval,
    decision: FileApprovalDecision,
  ): void {
    if (decision === 'dontSuggest') {
      // An action beside the answer: the card stays, without the offer, until the person decides.
      if (panel?.status === 'file' && panel.approval.id === approval.id) {
        panel = { ...panel, approval: { ...panel.approval, proposal: null } };
      }
      void currentAttrs?.agentFiles
        ?.decideFileApproval({ id: approval.id, owner: live.assistSession, decision })
        .catch(() => undefined);
      m.redraw();
      return;
    }
    panel = { status: 'busy', tabKey: live.key };
    void currentAttrs?.agentFiles
      ?.decideFileApproval({ id: approval.id, owner: live.assistSession, decision })
      .catch(() => undefined);
    m.redraw();
  }

  /** Tells the session the person declined; the assistant stops. */
  function declineApproved(live: LiveTerminal, command: string): void {
    panel = undefined;
    void currentAttrs?.client
      .assist({
        kind: 'ask',
        transcript: '',
        workingDirectory: live.shellDirectory ?? currentAttrs.location?.uri ?? '',
        sessionId: live.assistSession,
        toolResult: { command, declined: true },
      })
      .catch(() => undefined);
    m.redraw();
  }

  /** Asks about a block, or the last one; without command blocks the visible output is used. */
  function askAboutBlock(
    live: LiveTerminal,
    request: string,
    label: string,
    block?: CommandBlock<IMarker>,
  ): void {
    const target = block ?? live.blocks.blocks.at(-1);
    askAssistant(live, request, {
      display: label,
      keepTypedLine: true,
      ...(target === undefined ? { scrollback: true } : { upTo: target }),
    });
  }

  function explain(live: LiveTerminal, block?: CommandBlock<IMarker>): void {
    askAboutBlock(live, EXPLAIN_REQUEST, t('terminal', 'blockExplain'), block);
  }

  function fix(live: LiveTerminal, block?: CommandBlock<IMarker>): void {
    askAboutBlock(live, FIX_REQUEST, t('terminal', 'blockFix'), block);
  }

  /** Ends a tab's terminal and forgets its assistant conversation. */
  function disposeLive(live: LiveTerminal): void {
    live.terminal.dispose();
    live.awaiting = undefined;
    void currentAttrs?.client.assistClose(live.assistSession).catch(() => undefined);
  }

  /** Types a command at the prompt without pressing Enter: the person runs it. */
  function insertCommand(live: LiveTerminal, command: string): void {
    const attrs = currentAttrs;
    if (attrs === undefined || live.sessionId === undefined) return;
    void attrs.client.write(live.sessionId, new TextEncoder().encode(command));
    live.typed = { text: `${live.typed.text}${command}`, known: live.typed.known };
    live.terminal.focus();
    panel = undefined;
    editing = undefined;
    m.redraw();
  }

  /**
   * Types `text` at the active tab's prompt, without Enter, when that terminal runs on `host`.
   * Returns whether the text was typed.
   */
  function insertAtPrompt(text: string, host: string): boolean {
    const key = currentAttrs?.tabKey;
    const live = key === undefined ? undefined : terminals.get(key);
    if (live === undefined || live.sessionId === undefined || live.host !== host) return false;
    writeToShell(live, text);
    live.typed = { text: `${live.typed.text}${text}`, known: live.typed.known };
    live.terminal.focus();
    m.redraw();
    return true;
  }

  function writeToShell(live: LiveTerminal, text: string): void {
    const attrs = currentAttrs;
    if (attrs === undefined || live.sessionId === undefined) return;
    void attrs.client.write(live.sessionId, new TextEncoder().encode(text));
  }

  function copyText(text: string): void {
    void navigator.clipboard.writeText(text).catch(() => undefined);
  }

  /** Copies the selected terminal text. Returns whether there was a selection. */
  function copySelection(live: LiveTerminal): boolean {
    const text = live.terminal.getSelection();
    if (text === '') return false;
    copyText(text);
    return true;
  }

  /** Pastes the clipboard as if typed (bracketed when the shell asked for it). */
  function pasteClipboard(live: LiveTerminal): void {
    void navigator.clipboard
      .readText()
      .then((text) => {
        if (text !== '') live.terminal.paste(text);
      })
      .catch(() => undefined);
  }

  /**
   * On Windows the word-delete chord arrives as the ConPTY key byte; a line known to the typed-input
   * tracker is deleted with backspaces instead, as `cmd.exe` has no word delete.
   */
  function wordDeleteInput(live: LiveTerminal, data: string): string {
    return data === '\x08' ? (wordBackspaces(live.typed) ?? data) : data;
  }

  /** Whether `uri` is `root` or below it. */
  function isWithin(uri: string, root: string): boolean {
    const base = root.replace(/\/$/, '');
    return uri === base || uri.startsWith(`${base}/`);
  }

  /** The folder the assistant works in: where the shell is now, else the pane's folder. */
  function currentRoot(live: LiveTerminal, location: Location): Location {
    return live.shellDirectory === undefined ? location : { ...location, uri: live.shellDirectory };
  }

  /** Records a shell mark; a finished command becomes a block with its own actions. */
  /** The shell reported its folder: the pane follows, unless it is already there. */
  function shellFolderChanged(live: LiveTerminal, path: string): void {
    const localUri = fileUriOfPath(path);
    live.shellDirectory =
      live.host === 'local' ? localUri : `${live.host}${localUri.slice('file://'.length)}`;
    if (live.folder === path) return;
    live.folder = path;
    const attrs = currentAttrs;
    if (attrs?.followPane === true && attrs.location !== undefined) {
      attrs.onFollowFolder?.(terminalHost(attrs.location), path);
    }
  }

  /**
   * The pane moved to another folder: a shell waiting at an empty prompt follows with `cd`. The
   * terminal is never touched while a program runs or something is typed, and the folder is
   * remembered either way so the two are not compared again until the pane moves.
   */
  function paneFolderChanged(live: LiveTerminal, attrs: TerminalDrawerAttrs): void {
    const path = attrs.location === undefined ? undefined : absolutePathOf(attrs.location.uri);
    // A Windows folder (`/C:/..`) cannot be reached with the POSIX `cd` typed below.
    if (path === undefined || !path.startsWith('/') || /^\/[A-Za-z]:/.test(path)) return;
    const previous = live.folder;
    live.folder = path;
    if (previous === undefined || previous === path || attrs.followPane !== true) return;
    const idle =
      live.ready &&
      live.sessionId !== undefined &&
      live.markSeen &&
      live.atPrompt &&
      !isBusy(live) &&
      live.typed.known &&
      live.typed.text === '';
    // A leading space: following the pane is not something the person typed.
    if (idle) writeToShell(live, ` ${cdCommand(path)}\r`);
  }

  function onShellMark(live: LiveTerminal, payload: string): void {
    const mark = parseShellMark(payload);
    if (mark === undefined) return;
    if (mark.kind === 'cwd') {
      shellFolderChanged(live, mark.path);
      return;
    }
    live.markSeen = true;
    markReady(live);
    if (mark.kind === 'prompt') {
      live.atPrompt = true;
      live.pendingCommand = '';
    }
    if (mark.kind === 'output') live.atPrompt = false;
    const block = live.blocks.apply(
      mark,
      () => live.terminal.registerMarker(0),
      () => live.pendingCommand,
    );
    if (mark.kind === 'output') live.pendingCommand = '';
    if (block === undefined) return;
    live.atPrompt = true;
    // The strip offers Explain and Fix according to the newest block.
    m.redraw();
    const awaiting = live.awaiting;
    live.awaiting = undefined;
    awaiting?.(block);
    const decoration = live.terminal.registerDecoration({
      marker: block.promptMark,
      // One cell at the right edge: a status dot that shows the actions on hover, so it never
      // covers the command. (xterm.js only positions a right anchor for a non-zero `x`, so the
      // stylesheet pins it to the edge.)
      anchor: 'right',
      width: 1,
      height: 1,
    });
    if (decoration === undefined) return;
    live.decorations.set(block.id, decoration);
    decoration.onRender((element) => {
      element.classList.add('fm-terminal-block-decoration');
      m.render(element, blockActions(live, block));
    });
  }

  /** The actions shown on a finished block's prompt line. */
  /** The output of a finished block, as plain text. */
  function blockOutput(live: LiveTerminal, block: CommandBlock<IMarker>): string {
    return linesText(live.terminal, block.outputMark.line, block.endMark.line).join('\n');
  }

  function blockActions(live: LiveTerminal, block: CommandBlock<IMarker>): m.Children {
    const failed = block.exitCode !== 0;
    const action = (label: string, shortcut: string, icon: m.Children, onclick: () => void) =>
      m(
        'button.fm-terminal-block-action',
        {
          type: 'button',
          title: `${label} (${shortcut})`,
          'aria-label': label,
          'aria-keyshortcuts': shortcut,
          onclick,
        },
        icon,
      );
    return m('.fm-terminal-block', [
      m('span.fm-terminal-block-status', {
        class: failed ? 'fm-terminal-block-status--failed' : 'fm-terminal-block-status--ok',
        title: failed ? t('terminal', 'blockFailed') : t('terminal', 'blockSucceeded'),
      }),
      assistantOn()
        ? action(t('terminal', 'blockExplain'), chordLabel('E'), sparklesIcon({ size: 14 }), () =>
            explain(live, block),
          )
        : undefined,
      assistantOn() && failed
        ? action(t('terminal', 'blockFix'), chordLabel('F'), wrenchIcon({ size: 14 }), () =>
            fix(live, block),
          )
        : undefined,
      action(t('terminal', 'blockCopy'), chordLabel('C'), copyIcon({ size: 14 }), () =>
        copyText(blockOutput(live, block)),
      ),
      action(t('terminal', 'blockRerun'), chordLabel('R'), refreshIcon({ size: 14 }), () =>
        rerunBlock(live, block),
      ),
    ]);
  }

  function rerunBlock(live: LiveTerminal, block: CommandBlock<IMarker>): void {
    if (block.command !== '') writeToShell(live, `${block.command}\r`);
  }

  /**
   * Keys owned by the assistant and the command blocks (task 0333). While an answer is shown,
   * Enter inserts it, Ctrl+E edits it and Ctrl+C or Escape rejects it; those keys reach the shell
   * again once the answer is gone. Ctrl+Shift+E/F/C/R/S (Cmd+Shift on a Mac too) act on the last command block or the session. Alt+Y and
   * Alt+N answer the shell-integration prompt. Returns whether the key was used.
   */
  function assistantKey(event: KeyboardEvent): boolean {
    const attrs = currentAttrs;
    const key = attrs?.tabKey;
    const live = key === undefined ? undefined : terminals.get(key);
    const name = event.key.toLowerCase();
    const plain = !event.ctrlKey && !event.altKey && !event.metaKey && !event.shiftKey;
    const ctrl = event.ctrlKey && !event.altKey && !event.metaKey && !event.shiftKey;
    const ctrlShift =
      event.shiftKey &&
      !event.altKey &&
      (IS_MAC ? event.ctrlKey !== event.metaKey : event.ctrlKey && !event.metaKey);

    if (
      event.altKey &&
      !event.ctrlKey &&
      !event.metaKey &&
      (name === 'y' || name === 'n') &&
      attrs?.shellIntegration === 'unset' &&
      attrs.onShellIntegrationChoice !== undefined
    ) {
      chooseShellIntegration(live, name === 'y' ? 'enabled' : 'disabled');
      return true;
    }

    const shown = panel !== undefined && panel.tabKey === key ? panel : undefined;
    if (shown?.status === 'busy' && live !== undefined) {
      if ((plain && event.key === 'Escape') || (ctrl && name === 'c')) {
        cancelBusy(live);
        return true;
      }
    }
    // Enter belongs to the shell while something is typed (for example the next # question).
    const lineEmpty = live !== undefined && live.typed.text === '';
    if (shown?.status === 'approve' && live !== undefined) {
      if (plain && event.key === 'Enter' && lineEmpty) {
        if (live.markSeen) runApproved(live, shown.command);
        else insertCommand(live, shown.command);
        return true;
      }
      if ((plain && event.key === 'Escape') || (ctrl && name === 'c')) {
        declineApproved(live, shown.command);
        return true;
      }
    }
    if (shown?.status === 'file' && live !== undefined) {
      if (plain && event.key === 'Enter' && lineEmpty) {
        answerFile(live, shown.approval, 'thisQuestion');
        return true;
      }
      if ((plain && event.key === 'Escape') || (ctrl && name === 'c')) {
        answerFile(live, shown.approval, 'decline');
        return true;
      }
    }
    if (shown?.status === 'running' && live !== undefined && plain && event.key === 'Escape') {
      live.awaiting = undefined;
      rejectAnswer();
      return true;
    }
    if (shown?.status === 'suggest' && live !== undefined) {
      if (plain && event.key === 'Enter' && lineEmpty) {
        insertCommand(live, shown.command);
        return true;
      }
      if (plain && event.key === 'Escape') {
        rejectAnswer();
        return true;
      }
      if (ctrl && name === 'e') {
        editing = shown.command;
        m.redraw();
        return true;
      }
      if (ctrl && name === 'c') {
        rejectAnswer();
        return true;
      }
    }

    if (live === undefined || !ctrlShift) return false;
    if (!assistantOn() && (name === 'e' || name === 'f')) return false;
    if (name === 'e') {
      explain(live);
      return true;
    }
    if (name === 'f') {
      fix(live);
      return true;
    }
    if (name === 's') return saveAsNote(live);
    const block = live.blocks.blocks.at(-1);
    if (block === undefined) return false;
    if (name === 'c') copyText(blockOutput(live, block));
    else if (name === 'r') rerunBlock(live, block);
    else return false;
    return true;
  }

  function rejectAnswer(): void {
    panel = undefined;
    editing = undefined;
    m.redraw();
  }

  /** Accepts the shown suggestion by typing its remainder, as if the person had typed it. */
  function acceptSuggestion(live: LiveTerminal): boolean {
    if (live.suggestion === undefined || live.sessionId === undefined) return false;
    const remainder = live.suggestion;
    live.typed = { text: `${live.typed.text}${remainder}`, known: true };
    live.suggestion = undefined;
    writeToShell(live, remainder);
    m.redraw();
    return true;
  }

  /** Keyboard input: held until the shell is ready, then tracked and sent. */
  function typeInput(live: LiveTerminal, data: string): void {
    // The chat input does not need the shell, so `#` opens it even before the shell is ready.
    if (!live.ready && live.pendingInput.length === 0 && openComposerFor(live, data)) return;
    if (!live.ready) live.pendingInput.push(data);
    else if (live.sessionId !== undefined) onTypedData(live, data);
  }

  /** Most questions remembered per tab. */
  const MAX_QUESTIONS = 100;

  /** Keeps a question for Up/Down recall. */
  function rememberQuestion(live: LiveTerminal, question: string): void {
    if (live.questions.at(-1) !== question) live.questions.push(question);
    if (live.questions.length > MAX_QUESTIONS) live.questions.shift();
  }

  /** Opens the chat input (or adds to it) and moves focus there. */
  function openComposer(live: LiveTerminal, text = ''): void {
    live.composer = `${live.composer ?? ''}${text}`;
    live.composerFocus = true;
    live.suggestion = undefined;
    live.recallIndex = undefined;
    // Drawn and focused now, so the keys typed right after `#` land in the input, not the shell.
    m.redraw.sync();
    live.composerCaret = live.composer.length;
    prefetchMentionFiles(live, live.composerCaret);
  }

  /** Closes the chat input and gives the keyboard back to the shell. */
  function closeComposer(live: LiveTerminal): void {
    live.composer = undefined;
    live.recallIndex = undefined;
    live.terminal.focus();
    m.redraw();
  }

  /**
   * Sends the question in the chat input; while an answer is being written it waits for that
   * answer (one question at a time). The input stays open for the next one.
   */
  function submitComposer(live: LiveTerminal): void {
    const question = (live.composer ?? '').trim();
    if (question === '' || live.queued !== undefined) return;
    live.composer = '';
    live.recallIndex = undefined;
    rememberQuestion(live, question);
    if (!isBusy(live)) submitQuestion(live, question);
    else if (!steer(live, question)) live.queued = question;
    m.redraw();
  }

  /**
   * Sends a message to the running request (task 0355); `false` when it cannot be (a slash
   * command, no host support, or a full queue), so it waits for the answer instead.
   */
  function steer(live: LiveTerminal, text: string): boolean {
    const send = currentAttrs?.client.assistSteer;
    if (send === undefined || parseSlash(text) !== undefined || live.steering.length >= 8) {
      return false;
    }
    if (panel?.status !== 'busy' || panel.tabKey !== live.key) return false;
    live.steering.push(text);
    send(live.assistSession, text).then(
      (queued) => {
        if (queued) return;
        // Not taken: it is asked once the answer is done.
        const index = live.steering.indexOf(text);
        if (index >= 0) live.steering.splice(index, 1);
        live.queued = live.queued === undefined ? text : `${live.queued}\n${text}`;
        m.redraw();
      },
      () => undefined,
    );
    return true;
  }

  /**
   * Up/Down in the chat input walks through the questions asked in this tab, like a shell's
   * history; Down past the newest brings back what was being written.
   */
  function recallQuestion(live: LiveTerminal, direction: 'older' | 'newer'): boolean {
    if (live.composer === undefined) return false;
    const last = live.questions.length - 1;
    if (last < 0) return false;
    let index: number | undefined;
    let draft = live.recallDraft;
    if (direction === 'older') {
      if (live.recallIndex === undefined) draft = live.composer;
      index = live.recallIndex === undefined ? last : Math.max(0, live.recallIndex - 1);
    } else {
      if (live.recallIndex === undefined) return false;
      index = live.recallIndex >= last ? undefined : live.recallIndex + 1;
    }
    live.composer = index === undefined ? draft : (live.questions[index] ?? '');
    live.recallDraft = draft;
    live.recallIndex = index;
    m.redraw();
    return true;
  }

  /**
   * Tab in the chat input: `/par` completes a command or skill name; `@par` completes a path under
   * the session's root (task 0343), or in the terminal's folder when the host cannot list a tree.
   */
  function completeInComposer(live: LiveTerminal): boolean {
    const attrs = currentAttrs;
    const location = attrs?.location;
    const text = live.composer;
    if (attrs === undefined || location === undefined || text === undefined) return false;
    const line = composerLine(text);
    const apply = (completion: { erase: number; insert: string } | undefined): void => {
      // The question may have changed while the names were read.
      if (completion === undefined || live.composer !== text) return;
      live.composer = completed(text, completion);
      m.redraw();
    };
    const warn = (error: unknown): void => {
      console.warn('Reading names for completion failed.', error);
    };
    if (typedSlash(line) !== undefined) {
      void skillNames(live, attrs.client, currentRoot(live, location))
        .then((skills) => apply(completeSlash(line, slashNames(skills.map((skill) => skill.name)))))
        .catch(warn);
      return true;
    }
    if (!/(?:^|\s)@(?:"[^"]*|'[^']*|\S*)$/.test(text)) return false;
    if (attrs.client.assistFiles !== undefined) {
      void treeFiles(live, attrs.client, currentRoot(live, location))
        .then((files) => apply(completeMentionInTree(line, files)))
        .catch(warn);
      return true;
    }
    if (attrs.listFolder === undefined) return false;
    void attrs
      .listFolder(location)
      .then((names) => apply(completeMention(line, names)))
      .catch(warn);
    return true;
  }

  /**
   * Keys in the chat input. On an empty input the answer's keys work as in the shell (Enter runs
   * or inserts the proposed command, Esc declines it); Esc also stops an answer being written.
   * Enter sends the question, Shift+Enter starts a new line, Tab completes, Up/Down recall
   * earlier questions, and Esc (or Backspace on an empty input) goes back to the shell.
   */
  function composerKey(live: LiveTerminal, event: KeyboardEvent): void {
    const input = event.currentTarget as HTMLTextAreaElement;
    const text = live.composer ?? '';
    const plain = !event.ctrlKey && !event.altKey && !event.metaKey && !event.shiftKey;
    const chord = event.shiftKey && (event.ctrlKey || event.metaKey) && !event.altKey;
    const toggle =
      (plain && event.key === 'F12') ||
      (event.ctrlKey && !event.shiftKey && !event.altKey && event.key === '`');
    const used = (): void => {
      event.preventDefault();
      event.stopPropagation();
    };
    // The drawer's toggle keys still reach the file manager.
    if (toggle) return;
    event.stopPropagation();
    if (event.isComposing || handleTextareaLineKey(event, input)) return;
    if ((text === '' || event.key === 'Escape' || chord) && assistantKey(event)) {
      used();
      return;
    }
    const caret = input.selectionStart ?? text.length;
    const collapsed = caret === (input.selectionEnd ?? caret);
    live.composerCaret = caret;
    const menu = composerMenuOf(live);
    if (plain && menu !== undefined && menu.entries.length > 0) {
      const current = Math.min(live.composerMenuIndex, menu.entries.length - 1);
      if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
        used();
        live.composerMenuIndex = movedIndex(
          current,
          menu.entries.length,
          event.key === 'ArrowDown' ? 1 : -1,
        );
        m.redraw();
        return;
      }
      if (event.key === 'Escape') {
        used();
        live.composerMenuDismissed = true;
        m.redraw();
        return;
      }
      // A command typed in full is sent by Enter, not chosen again.
      const entry = menu.entries[current];
      const sends =
        event.key === 'Enter' && entry !== undefined && typedInFull(menu.trigger, entry);
      if ((event.key === 'Tab' || event.key === 'Enter') && !sends) {
        used();
        if (entry !== undefined) chooseComposerEntry(live, menu, entry);
        return;
      }
    }
    if (plain && event.key === 'Enter') {
      used();
      submitComposer(live);
    } else if (plain && event.key === 'Escape') {
      used();
      closeComposer(live);
    } else if (plain && event.key === 'Backspace' && text === '') {
      used();
      closeComposer(live);
    } else if (plain && event.key === 'Tab') {
      if (collapsed && caret === text.length && completeInComposer(live)) used();
    } else if (
      plain &&
      collapsed &&
      ((event.key === 'ArrowUp' && caretOnFirstLine(text, caret)) ||
        (event.key === 'ArrowDown' && caretOnLastLine(text, caret)))
    ) {
      if (recallQuestion(live, event.key === 'ArrowUp' ? 'older' : 'newer')) used();
    }
  }

  /** Marks the completion listings as possibly out of date. */
  function markStale(live: LiveTerminal): void {
    live.fileLoad = undefined;
    if (live.fileCache !== undefined) live.fileCache.stale = true;
    if (live.skillCache !== undefined) live.skillCache.stale = true;
  }

  /** The paths under `root`, from the cache unless something may have changed them. */
  async function treeFiles(
    live: LiveTerminal,
    client: TerminalClient,
    root: Location,
  ): Promise<readonly string[]> {
    const cached = live.fileCache;
    if (cached !== undefined && cached.root === root.uri && !cached.stale) return cached.names;
    if (live.fileLoad?.root === root.uri) return live.fileLoad.files;
    const token = {};
    const read = async (): Promise<readonly string[]> => {
      const listed = (await client.assistFiles?.(root.uri)) ?? { files: [], truncated: false };
      // Kept only if nothing changed the tree while it was read.
      if (live.fileLoad?.token === token) {
        live.fileCache = { root: root.uri, names: listed.files, stale: false };
        live.fileLoad = undefined;
      }
      return listed.files;
    };
    const load = { root: root.uri, token, files: read() };
    live.fileLoad = load;
    return load.files;
  }

  /**
   * Starts reading the paths as soon as `@` is typed in the chat input, so the listing is usually
   * ready by the time Tab is pressed (over SSH a large tree takes a while). Nothing is read when
   * the cached listing is still current.
   */
  function prefetchMentionFiles(live: LiveTerminal, caret: number): void {
    const attrs = currentAttrs;
    const location = attrs?.location;
    if (attrs === undefined || location === undefined || !assistantOn()) return;
    const root = currentRoot(live, location);
    const trigger = triggerAt(live.composer ?? '', caret);
    // The menu lists what it has read; the redraw shows it once the names arrive.
    if (trigger?.kind === 'slash') {
      void skillNames(live, attrs.client, root)
        .then(() => m.redraw())
        .catch((error: unknown) => console.warn('Reading the skills failed.', error));
    } else if (trigger?.kind === 'mention' && attrs.client.assistFiles !== undefined) {
      void treeFiles(live, attrs.client, root)
        .then(() => m.redraw())
        .catch((error: unknown) => {
          console.warn('Reading the paths for @ completion failed.', error);
          live.fileLoad = undefined;
        });
    }
  }

  /** The "/" and "@" menu as it stands: the trigger at the caret, and what it offers (cached). */
  function composerMenuOf(
    live: LiveTerminal,
  ): { readonly trigger: MenuTrigger; readonly entries: MenuEntry[] } | undefined {
    if (live.composerMenuDismissed) return undefined;
    const trigger = triggerAt(live.composer ?? '', live.composerCaret);
    if (trigger === undefined) return undefined;
    const entries: MenuEntry[] = [
      ...SLASH_COMMANDS.map((name): MenuEntry => ({ kind: 'command', name, label: '' })),
      ...(live.skillCache?.skills ?? []).map(
        (skill): MenuEntry => ({ kind: 'skill', name: skill.name, label: skill.description }),
      ),
      ...(live.fileCache?.names ?? []).map(
        (path): MenuEntry => ({ kind: 'file', name: path, label: '' }),
      ),
    ];
    return { trigger, entries: matchingEntries(trigger, entries) };
  }

  /** Puts the chosen command, skill or path in the composer in place of what was typed after the trigger. */
  function chooseComposerEntry(
    live: LiveTerminal,
    menu: { readonly trigger: MenuTrigger },
    entry: MenuEntry,
  ): void {
    const next = applyEntry(live.composer ?? '', live.composerCaret, menu.trigger, entry);
    live.composer = next.text;
    live.composerCaret = next.caret;
    live.composerMenuIndex = 0;
    live.composerMenuDismissed = false;
    live.composerFocus = true;
    m.redraw();
  }

  /** The "/" and "@" menu above the composer. */
  function composerMenuView(live: LiveTerminal) {
    const menu = composerMenuOf(live);
    if (menu === undefined) return undefined;
    return composerMenu(
      menu.entries,
      live.composerMenuIndex,
      (entry) => chooseComposerEntry(live, menu, entry),
      t('terminal', 'composerMenu'),
    );
  }
  /** The skill names `/` completes in `root`, cached like the paths. */
  async function skillNames(
    live: LiveTerminal,
    client: TerminalClient,
    root: Location,
  ): Promise<readonly SkillListing[]> {
    const cached = live.skillCache;
    if (cached !== undefined && cached.root === root.uri && !cached.stale) return cached.skills;
    const listed = (await client.assistSkills?.(root.uri)) ?? [];
    const skills = listed.map((skill) => ({ name: skill.name, description: skill.description }));
    live.skillCache = { root: root.uri, skills, stale: false };
    return skills;
  }

  /** A `#` question: a `/` command runs here, `/skill rest` asks with that skill, else it is asked. */
  function submitQuestion(live: LiveTerminal, question: string): void {
    const slash = parseSlash(question);
    if (slash === undefined) {
      askAssistant(live, question);
      return;
    }
    if (slash.kind === 'skill') {
      const asked =
        slash.rest === '' ? t('terminal', 'slashUseSkill', { name: slash.name }) : slash.rest;
      askAssistant(live, asked, { display: question, skill: slash.name });
      return;
    }
    runSlashCommand(live, question, slash.name, slash.argument);
  }

  /** Writes a command's output under its question line, then gives the prompt back. */
  function showCommandOutput(live: LiveTerminal, question: string, text: string): void {
    live.terminal.write(`\r\x1b[2K${questionAnsi(question, live.terminal.cols)}${text}`, () =>
      releasePrompt(live),
    );
  }

  /** Runs `/new`, `/clear`, `/compact`, `/model` or `/help` (task 0343). */
  function runSlashCommand(
    live: LiveTerminal,
    question: string,
    name: SlashCommandName,
    argument: string,
  ): void {
    const attrs = currentAttrs;
    if (attrs === undefined) return;
    live.typed = EMPTY_INPUT;
    live.suggestion = undefined;
    const forget = (): void => {
      live.requestId += 1;
      void attrs.client.assistClose(live.assistSession).catch(() => undefined);
      live.assistSession = crypto.randomUUID();
      live.models = [];
    };
    switch (name) {
      case 'new': {
        forget();
        live.assistRoot =
          attrs.location === undefined
            ? undefined
            : { ...attrs.location, uri: live.shellDirectory ?? attrs.location.uri };
        live.fileCache = undefined;
        live.fileLoad = undefined;
        live.skillCache = undefined;
        live.assistActive = false;
        const folder = live.assistRoot?.uri ?? '';
        showCommandOutput(live, question, infoAnsi([t('terminal', 'slashNew', { folder })]));
        return;
      }
      case 'clear':
        forget();
        showCommandOutput(live, question, infoAnsi([t('terminal', 'slashCleared')]));
        return;
      case 'help':
        showCommandOutput(
          live,
          question,
          infoAnsi(SLASH_COMMANDS.map((command) => `/${command}  ${slashHelp(command)}`)),
        );
        return;
      case 'compact':
        runAsyncCommand(live, question, async () => {
          if (attrs.client.assistCompact === undefined)
            return noticeAnsi(t('terminal', 'slashUnsupported'));
          await attrs.client.assistCompact(live.assistSession);
          return infoAnsi([t('terminal', 'slashCompacted')]);
        });
        return;
      case 'permissions':
        runAsyncCommand(live, question, async () => {
          const { lines, notice } = await permissionsOutput(attrs.permissions, argument);
          return notice ? noticeAnsi(lines.join('\n')) : infoAnsi(lines);
        });
        return;
      case 'remember':
        runAsyncCommand(live, question, async () => {
          const { lines, notice } = await rememberOutput(attrs.remember, argument);
          return notice ? noticeAnsi(lines.join('\n')) : infoAnsi(lines);
        });
        return;
      case 'model':
        runAsyncCommand(live, question, () => switchModel(live, attrs.models, argument));
        return;
      case 'resume':
        runAsyncCommand(live, question, () => resumeSession(live, argument));
        return;
      case 'fork':
        runAsyncCommand(live, question, () => forkSession(live, argument));
        return;
      case 'rewind':
        runAsyncCommand(live, question, () => rewindFiles(live, argument));
        return;
      case 'web': {
        // `/web` toggles, `/web on|off` sets; the setting must allow it at all.
        const choice = argument.trim().toLowerCase();
        live.webOff = choice === 'off' ? true : choice === 'on' ? false : !live.webOff;
        const text =
          attrs.allowWeb === false
            ? t('terminal', 'webDisabled')
            : live.webOff
              ? t('terminal', 'webOff')
              : t('terminal', 'webOn');
        showCommandOutput(live, question, infoAnsi([text]));
        return;
      }
      case 'effort': {
        // `/effort` shows the effort, `/effort <level>` sets it, `/effort default` clears it.
        const choice = argument.trim().toLowerCase();
        if (choice === 'default') live.thinking = undefined;
        else if (choice !== '' && isThinkingEffort(choice) && choice !== 'auto')
          live.thinking = choice;
        else if (choice !== '') {
          showCommandOutput(live, question, noticeAnsi(t('terminal', 'effortUnknown')));
          return;
        }
        const effort =
          live.thinking === undefined
            ? t('terminal', 'effortDefault')
            : thinkingLabel(live.thinking);
        showCommandOutput(live, question, infoAnsi([t('terminal', 'effortShown', { effort })]));
        return;
      }
      case 'mode': {
        // `/mode` shows the mode, `/mode <mode>` sets it, `/mode default` clears it (task 0391).
        if (argument.trim() !== '') {
          const choice = parsePermissionMode(argument);
          if (choice === undefined) {
            showCommandOutput(live, question, noticeAnsi(t('agentPermissions', 'modeUnknown')));
            return;
          }
          live.permissionMode = choice ?? undefined;
        }
        const mode =
          live.permissionMode === undefined
            ? t('agentPermissions', 'modeDefault')
            : permissionModeLabel(live.permissionMode);
        showCommandOutput(live, question, infoAnsi([t('agentPermissions', 'modeShown', { mode })]));
        return;
      }
      case 'auto': {
        const choice = argument.toLowerCase();
        live.autoApprove = choice === 'on' ? true : choice === 'off' ? false : !live.autoApprove;
        const text = live.autoApprove
          ? t('terminal', 'slashAutoOn')
          : t('terminal', 'slashAutoOff');
        showCommandOutput(live, question, infoAnsi([text]));
        return;
      }
    }
  }

  /** Runs a command that waits on the host, showing it as busy meanwhile. */
  function runAsyncCommand(
    live: LiveTerminal,
    question: string,
    work: () => Promise<string>,
  ): void {
    live.requestId += 1;
    const token = live.requestId;
    panel = { status: 'busy', tabKey: live.key };
    live.terminal.write(`\r\x1b[2K${questionAnsi(question, live.terminal.cols)}`);
    m.redraw();
    work()
      .then((text) => present(live, token, text, undefined))
      .catch((error: unknown) =>
        present(live, token, noticeAnsi(assistFailureText(String(error))), undefined),
      )
      .finally(() => m.redraw());
  }

  /**
   * `/resume`: lists the saved sessions; `/resume <n>` continues one in this tab (task 0354) and
   * `/resume delete <n>` deletes one (task 0359).
   */
  async function resumeSession(live: LiveTerminal, argument: string): Promise<string> {
    const client = currentAttrs?.client;
    if (client?.assistSaved === undefined || client.assistResume === undefined) {
      return noticeAnsi(t('terminal', 'slashUnsupported'));
    }
    const deleting = /^delete\s+/i.exec(argument);
    const number = Number.parseInt(
      deleting === null ? argument : argument.slice(deleting[0].length),
      10,
    );
    const chosen = Number.isInteger(number) ? live.savedSessions[number - 1] : undefined;
    if (chosen !== undefined && deleting !== null) {
      if (client.assistDeleteSaved === undefined)
        return noticeAnsi(t('terminal', 'slashUnsupported'));
      const deleted = await client.assistDeleteSaved(chosen.id);
      // Numbers shown before stay valid for the sessions that are left.
      live.savedSessions = live.savedSessions.map((saved) =>
        saved.id === chosen.id ? { ...saved, title: '—', questions: 0 } : saved,
      );
      if (!deleted) return noticeAnsi(t('terminal', 'resumeGone'));
      return infoAnsi([t('terminal', 'resumeDeleted', { title: chosen.title })]);
    }
    if (chosen === undefined) {
      live.savedSessions = (await client.assistSaved())
        .filter((saved) => saved.id !== live.assistSession)
        .slice(0, 20);
      if (live.savedSessions.length === 0) return infoAnsi([t('terminal', 'resumeNone')]);
      return infoAnsi([
        t('terminal', 'resumeList'),
        ...live.savedSessions.map(
          (saved, index) =>
            `${index + 1}. ${saved.title}  (${saved.questions}, ${saved.updatedAt.slice(0, 10)}, ${saved.folder})`,
        ),
      ]);
    }
    // A new id: going on saves under it, so neither the saved session nor this tab's earlier one
    // is overwritten.
    const into = crypto.randomUUID();
    const resumed = await client.assistResume(chosen.id, into);
    if (resumed === null) return noticeAnsi(t('terminal', 'resumeGone'));
    switchSession(live, into);
    return infoAnsi([t('terminal', 'resumed', { title: resumed.title, count: resumed.questions })]);
  }

  /**
   * `/fork`: lists this session's questions; `/fork <n>` starts a new session with the history
   * before question n and puts that question in the input to ask again or change (task 0359).
   */
  async function forkSession(live: LiveTerminal, argument: string): Promise<string> {
    const client = currentAttrs?.client;
    if (client?.assistQuestions === undefined || client.assistFork === undefined) {
      return noticeAnsi(t('terminal', 'slashUnsupported'));
    }
    const number = Number.parseInt(argument, 10);
    if (!Number.isInteger(number)) {
      const questions = await client.assistQuestions(live.assistSession);
      if (questions.length === 0) return infoAnsi([t('terminal', 'forkNone')]);
      return infoAnsi([
        t('terminal', 'forkList'),
        ...questions.map((asked, index) => `${index + 1}. ${asked.split('\n')[0] ?? ''}`),
      ]);
    }
    const into = crypto.randomUUID();
    const asked = await client.assistFork(live.assistSession, number, into);
    if (asked === null) return noticeAnsi(t('terminal', 'forkGone', { number }));
    switchSession(live, into);
    live.composer = asked;
    live.composerFocus = true;
    return infoAnsi([t('terminal', 'forked', { number })]);
  }

  /**
   * `/rewind`: lists the questions where the assistant changed files; `/rewind <n>` puts those
   * files back as they were before question n, and later ones too (task 0397). A file you changed
   * since is left alone and named; `/rewind <n> force` overwrites those as well. The conversation
   * is not cut: `/fork` does that.
   */
  async function rewindFiles(live: LiveTerminal, argument: string): Promise<string> {
    const attrs = currentAttrs;
    const agentFiles = attrs?.agentFiles;
    if (agentFiles === undefined) {
      return noticeAnsi(t('terminal', 'slashUnsupported'));
    }
    try {
      const turns = await agentFiles.listAgentCheckpoints(live.assistSession);
      if (turns.length === 0) return infoAnsi([t('terminal', 'rewindNone')]);
      const [first = '', option = ''] = argument.trim().split(/\s+/);
      const number = Number.parseInt(first, 10);
      const chosen = Number.isInteger(number) ? turns[number - 1] : undefined;
      if (chosen === undefined) {
        return infoAnsi([
          t('terminal', 'rewindList'),
          ...turns.map(
            (turn, index) =>
              `${index + 1}. ${turn.question.split('\n')[0] ?? ''} (${turn.files.join(', ')})`,
          ),
        ]);
      }
      // The files are named relative to the folder the assistant worked in.
      const folder = live.assistRoot?.uri ?? live.shellDirectory ?? attrs?.location?.uri;
      if (folder === undefined) return noticeAnsi(t('terminal', 'slashUnsupported'));
      const report = await agentFiles.rewindAgentFiles({
        key: live.assistSession,
        folder,
        turn: chosen.turn,
        force: option.toLowerCase() === 'force',
      });
      const kept = [...report.conflicts, ...report.failed].map((problem) => problem.path);
      if (kept.length > 0) {
        return noticeAnsi(t('terminal', 'rewindKept', { files: kept.join(', '), number }));
      }
      return infoAnsi([
        t('terminal', 'rewindDone', {
          count: report.restored.length + report.removed.length,
          number,
        }),
      ]);
    } catch {
      return noticeAnsi(t('terminal', 'rewindFailed'));
    }
  }

  /** Makes `into` this tab's assistant session; the earlier one stays saved, not in memory. */
  function switchSession(live: LiveTerminal, into: string): void {
    void currentAttrs?.client.assistClose(live.assistSession).catch(() => undefined);
    live.assistSession = into;
    live.assistActive = true;
  }

  /** `/model`: lists the chat models; `/model <n|name>` switches the chat role to one. */
  async function switchModel(
    live: LiveTerminal,
    models: TerminalModels | undefined,
    argument: string,
  ): Promise<string> {
    if (models === undefined) return noticeAnsi(t('terminal', 'slashUnsupported'));
    if (argument !== '' && live.models.length > 0) {
      const choice = pickModel(live.models, argument);
      if (choice !== undefined) {
        await models.select(choice);
        live.models = live.models.map((known) => ({
          ...known,
          current: known.profileId === choice.profileId && known.model === choice.model,
        }));
        return infoAnsi([
          t('terminal', 'slashModelSet', { model: choice.model, profile: choice.profileName }),
        ]);
      }
    }
    const { profiles, chat } = await models.list();
    const discovered = new Map<string, readonly string[]>();
    await Promise.all(
      profiles.map(async (profile) => {
        const found = await models.discover(profile.id).catch(() => []);
        discovered.set(profile.id, found);
      }),
    );
    live.models = modelChoices(profiles, chat, discovered);
    if (argument !== '') {
      const choice = pickModel(live.models, argument);
      if (choice === undefined)
        return noticeAnsi(t('terminal', 'slashModelUnknown', { name: argument }));
      return switchModel(live, models, argument);
    }
    if (live.models.length === 0) return noticeAnsi(t('terminal', 'assistRoleNotAssigned'));
    return infoAnsi([...modelLines(live.models), t('terminal', 'slashModelPick')]);
  }

  /** Whether nothing is typed on the shell's line; read from the screen when it was not followed. */
  function lineIsEmpty(live: LiveTerminal): boolean {
    if (live.typed.known) return live.typed.text === '';
    return promptIsEmpty(cursorLine(live.terminal));
  }

  /** `#` at an empty prompt opens the chat input; the shell never sees the question. */
  function openComposerFor(live: LiveTerminal, data: string): boolean {
    const atPrompt = live.atPrompt || !live.markSeen;
    if (!atPrompt || !assistantOn() || !lineIsEmpty(live)) return false;
    const opening = composerOpening(data);
    if (opening === undefined) return false;
    openComposer(live, opening.text);
    if (opening.submit) submitComposer(live);
    return true;
  }

  function onTypedData(live: LiveTerminal, data: string): void {
    if (isBusy(live)) {
      // The terminal shows the answer where the prompt was; keys wait for the prompt to return.
      live.held.push(data);
      return;
    }
    if (openComposerFor(live, data)) return;
    const atPrompt = live.atPrompt || !live.markSeen;
    const question =
      data === '\r' && atPrompt && assistantOn()
        ? questionAtPrompt(live.typed, cursorLine(live.terminal))
        : undefined;
    if (question !== undefined) {
      live.typed = EMPTY_INPUT;
      live.suggestion = undefined;
      writeToShell(live, '\x15');
      if (question !== '') {
        rememberQuestion(live, question);
        submitQuestion(live, question);
      }
      m.redraw();
      return;
    }
    const applied = applyTypedInput(live.typed, data);
    live.typed = applied.state;
    if (applied.submitted !== undefined && applied.submitted.trim() !== '') {
      const command = applied.submitted.trim();
      live.pendingCommand = command;
      // The command may create or remove files.
      markStale(live);
      live.history.push(command);
      if (live.history.length > MAX_HISTORY)
        live.history.splice(0, live.history.length - MAX_HISTORY);
    }
    const previous = live.suggestion;
    live.suggestion = atPrompt
      ? suggestionRemainder([...live.shellHistory, ...live.history], live.typed)
      : undefined;
    writeToShell(live, data);
    if (previous !== live.suggestion) m.redraw();
  }

  function ensure(attrs: TerminalDrawerAttrs, element: HTMLElement): void {
    if (!attrs.open) return;
    const location = attrs.location;
    const key = attrs.tabKey;
    if (location === undefined || key === undefined) return;
    const host = terminalHost(location);
    let live = terminals.get(key);
    if (live !== undefined && live.host !== host) {
      // The tab moved to another machine (local <-> SSH, or another connection): the shell it
      // holds would keep running on the old one.
      disposeLive(live);
      terminals.delete(key);
      live = undefined;
    }
    if (live === undefined) {
      const inheritedFontSize = Number.parseFloat(getComputedStyle(element).fontSize);
      const style = getComputedStyle(element);
      // xterm.js otherwise defaults to "courier-new, courier, monospace", which renders
      // noticeably larger than the app's own text at the same nominal font size.
      const inheritedFontFamily = style.getPropertyValue('--fm-font-mono').trim();
      const terminal = new Terminal({
        // `registerDecoration` (the block icons) is proposed API in xterm.js and throws without it.
        allowProposedApi: true,
        cursorBlink: true,
        convertEol: true,
        // Lighter than xterm's 400/700, closer to the weight of the panes' proportional text.
        fontWeight: 300,
        fontWeightBold: 500,
        fontSize: Number.isFinite(inheritedFontSize) ? inheritedFontSize : 12.88,
        ...(inheritedFontFamily === '' ? {} : { fontFamily: inheritedFontFamily }),
        theme: {
          background: style.getPropertyValue('--fm-surface').trim(),
          foreground: style.getPropertyValue('--fm-text').trim(),
          cursor: style.getPropertyValue('--fm-accent').trim(),
          selectionBackground: style.getPropertyValue('--fm-selection').trim(),
          ...ansiPalette(style),
        },
      });
      const fit = new FitAddon();
      terminal.loadAddon(fit);
      const surface = document.createElement('div');
      surface.className = 'fm-terminal-surface';
      const decorations = new Map<number, IDecoration>();
      const blocks = createBlockTracker<IMarker>({
        maxBlocks: MAX_BLOCKS,
        onEvict: (block) => {
          decorations.get(block.id)?.dispose();
          decorations.delete(block.id);
          for (const mark of [block.promptMark, block.outputMark, block.endMark]) mark.dispose();
        },
      });
      live = {
        key,
        host,
        terminal,
        fit,
        surface,
        blocks,
        decorations,
        typed: EMPTY_INPUT,
        folder: undefined,
        shellDirectory: undefined,
        history: [],
        shellHistory: [],
        questions: [],
        recallIndex: undefined,
        recallDraft: '',
        pendingCommand: '',
        atPrompt: true,
        markSeen: false,
        suggestion: undefined,
        assistSession: crypto.randomUUID(),
        // The other pane is rarely needed; the person can switch it on with its chip.
        removedChips: new Set<RemovableChipId>(['otherFolder']),
        awaiting: undefined,
        assistActive: false,
        held: [],
        requestId: 0,
        restoreLine: undefined,
        touchedChips: new Set(),
        ready: false,
        pendingInput: [],
        readyTimer: undefined,
        assistRoot: undefined,
        fileCache: undefined,
        skillCache: undefined,
        composerMenuIndex: 0,
        composerMenuDismissed: false,
        composerCaret: 0,
        fileLoad: undefined,
        models: [],
        savedSessions: [],
        composer: undefined,
        composerFocus: false,
        queued: undefined,
        steering: [],
        autoApprove: false,
        webOff: false,
        thinking: undefined,
        permissionMode: undefined,
      };
      terminals.set(key, live);
      const current = live;
      // A local shell's own history feeds suggestions too; a remote one has none to read (0333).
      if (host === 'local') {
        void currentAttrs?.client
          .shellHistory?.()
          .then((commands) => {
            current.shellHistory = commands;
          })
          .catch(() => undefined);
      }
      terminal.parser.registerOscHandler(133, (payload) => {
        onShellMark(current, payload);
        return true;
      });
      terminal.attachCustomKeyEventHandler((event) =>
        handleTerminalKeyEvent(event, {
          onToggle: () => {
            attrs.onToggle();
            m.redraw();
          },
          ...(attrs.onSwitchPane === undefined ? {} : { onSwitchPane: attrs.onSwitchPane }),
          ...(attrs.onCycleTab === undefined ? {} : { onCycleTab: attrs.onCycleTab }),
          ...(attrs.onFocusFolder === undefined ? {} : { onFocusFolder: attrs.onFocusFolder }),
          onAcceptSuggestion: () => acceptSuggestion(current),
          onAssistantKey: (event) => assistantKey(event),
          onShellInput: (data) => typeInput(current, wordDeleteInput(current, data)),
          ...(IS_MAC ? {} : { onCopySelection: () => copySelection(current) }),
          ...(IS_MAC ? {} : { onPaste: () => pasteClipboard(current) }),
        }),
      );
      terminal.onData((data) => typeInput(current, data));
      if (!IS_MAC) {
        // Windows/Linux terminals copy what is selected, and right-click copies or pastes.
        terminal.onSelectionChange(() => {
          if (terminal.hasSelection()) copySelection(current);
        });
        surface.addEventListener('contextmenu', (event) => {
          event.preventDefault();
          if (!copySelection(current)) pasteClipboard(current);
        });
      }
      showTerminalSurface(element, surface);
      terminal.open(surface);
    } else {
      showTerminalSurface(element, live.surface);
    }
    live.fit.fit();
    paneFolderChanged(live, attrs);
    const session = live;
    if (session.sessionId === undefined && session.opening === undefined) {
      const token = {};
      session.openToken = token;
      session.ready = false;
      session.opening = attrs.client
        .open(
          location,
          session.terminal.cols,
          session.terminal.rows,
          (event) => {
            if (session.openToken !== token) return;
            if (event.type === 'output') {
              session.terminal.write(new Uint8Array(event.data));
              // Ready after the output goes quiet; a shell with marks says so earlier, and one
              // that should send marks gets longer before it is trusted without them.
              armReady(session, attrs.shellIntegration === 'enabled' ? 1500 : 250);
            } else if (event.type === 'exited') {
              session.terminal.write(`\r\n\x1b[90m[${t('terminal', 'sessionEnded')}]\x1b[0m\r\n`);
              // Clear the dead session id so the next toggle/reopen redials
              // instead of silently reusing a session the backend already
              // discarded (the backend removes it from its own registry too).
              session.sessionId = undefined;
            }
          },
          attrs.shellIntegration === 'enabled',
        )
        .then((id) => {
          session.opening = undefined;
          if (session.openToken !== token) {
            // The session was restarted while it opened: this one is no longer wanted.
            void attrs.client.close(id);
            return;
          }
          session.sessionId = id;
          if (session.readyTimer === undefined) armReady(session, 400);
        })
        .catch(() => {
          session.opening = undefined;
        });
    } else if (session.sessionId !== undefined) {
      void attrs.client.resize(session.sessionId, session.terminal.cols, session.terminal.rows);
    }
  }

  /**
   * The strip under the terminal output, the drawer's status bar. It always ends with the status
   * line: in the shell, the folder; in the chat, what the next question sends (the context pills).
   * Above it come, when there is something to show, the command suggestion, the consent prompt,
   * the assistant's proposal and the chat input. The conversation itself is written into the
   * terminal, so there is no second scrolling area (tasks 0333, 0336, 0344).
   */
  function stripView(attrs: TerminalDrawerAttrs): m.Children {
    const live = attrs.tabKey === undefined ? undefined : terminals.get(attrs.tabKey);
    const shown = panel !== undefined && panel.tabKey === attrs.tabKey ? panel : undefined;
    const chatting = live !== undefined && assistantOn() && live.composer !== undefined;
    const suggestion =
      live?.suggestion === undefined
        ? undefined
        : m('.fm-terminal-suggestion', [
            m('span.fm-terminal-suggestion-hint', t('terminal', 'suggestionAccept')),
            m('code', highlightedShell(`${live.typed.text}${live.suggestion}`)),
          ]);
    return m('.fm-terminal-strip', [
      suggestion,
      attrs.location === undefined ? undefined : consentView(attrs, live),
      live !== undefined && shown !== undefined && assistantOn()
        ? statusRow(shown, live)
        : undefined,
      chatting ? composerView(live, shown) : undefined,
      statusLine(attrs, live, shown, chatting),
    ]);
  }

  /**
   * The bottom line: the folder (or, in the chat, the context pills), the assistant's actions,
   * then Ask and help. Close stays at the top right, in a gutter of its own beside the output.
   */
  function statusLine(
    attrs: TerminalDrawerAttrs,
    live: LiveTerminal | undefined,
    shown: AssistPanel | undefined,
    chatting: boolean,
  ): m.Children {
    const folder = attrs.location === undefined ? '' : folderLabel(attrs.location);
    const model = chatting ? chatModelName() : undefined;
    return m('.fm-terminal-statusbar', [
      live !== undefined && chatting
        ? contextRow(live, composerLine(live.composer ?? ''))
        : // Isolated, so the right-to-left trick that ellipsises the start leaves the path as is.
          m('span.fm-terminal-status-folder', { title: folder }, m('bdi', folder)),
      model !== undefined
        ? m('span.fm-terminal-status-model', { title: t('chat', 'modelTitle') }, model)
        : undefined,
      m('.fm-terminal-assist-buttons', [
        live !== undefined && assistantOn() ? assistActions(live, shown, chatting) : undefined,
        assistantOn() && attrs.location !== undefined && attrs.tabKey !== undefined
          ? m(
              'button.fm-terminal-status-ask',
              {
                type: 'button',
                class: chatting ? 'fm-terminal-status-ask--on' : undefined,
                'aria-pressed': String(chatting),
                ...tooltipEvents(() => t('terminal', 'composerOpenHelp'), 'above-left'),
                onclick: () => {
                  // Looked up on click: the tab's terminal is made after the first draw.
                  const current =
                    attrs.tabKey === undefined ? undefined : terminals.get(attrs.tabKey);
                  if (current === undefined) return;
                  if (current.composer === undefined) openComposer(current);
                  else closeComposer(current);
                },
              },
              [
                sparklesIcon({ size: 14 }),
                t('terminal', 'composerOpen'),
                m('kbd.fm-terminal-kbd', '#'),
              ],
            )
          : undefined,
        assistantOn()
          ? m(
              'button.fm-terminal-status-button.fm-terminal-help',
              {
                type: 'button',
                'aria-label': t('terminal', 'help'),
                ...tooltipEvents(() => t('terminal', 'help'), 'above-left'),
                'aria-haspopup': 'dialog',
                onclick: () => {
                  helpOpen = true;
                },
              },
              helpIcon({ size: 14 }),
            )
          : undefined,
      ]),
    ]);
  }

  /**
   * The chat input, while the person is talking to the assistant. Its accent edge and the sparkles
   * mark it apart from the shell, so it is clear where keys go; the arrow sends.
   */
  function composerView(live: LiveTerminal, shown: AssistPanel | undefined): m.Children {
    const text = live.composer ?? '';
    const busy = shown?.status === 'busy';
    const focus = ({ dom }: m.VnodeDOM): void => {
      if (!live.composerFocus) return;
      live.composerFocus = false;
      const input = dom as HTMLTextAreaElement;
      input.focus();
      input.setSelectionRange(input.value.length, input.value.length);
    };
    return m('.fm-terminal-composer-stack', [
      pendingView(live),
      m('.fm-terminal-composer', { class: busy ? 'fm-terminal-composer--busy' : undefined }, [
        composerMenuView(live),
        m('span.fm-terminal-composer-mark', { 'aria-hidden': 'true' }, sparklesIcon({ size: 14 })),
        m('textarea.fm-terminal-composer-input', {
          rows: Math.min(6, text.split('\n').length),
          value: text,
          spellcheck: false,
          placeholder: t('terminal', 'composerPlaceholder'),
          'aria-label': t('terminal', 'composerLabel'),
          oncreate: focus,
          onupdate: focus,
          oninput: (event: InputEvent) => {
            const field = event.target as HTMLTextAreaElement;
            live.composer = field.value;
            // The menu follows the end of the question, where the person types.
            live.composerCaret = field.value.length;
            live.composerMenuIndex = 0;
            live.composerMenuDismissed = false;
            live.recallIndex = undefined;
            prefetchMentionFiles(live, live.composerCaret);
          },
          onkeydown: (event: KeyboardEvent) => composerKey(live, event),
        }),
        live.queued === undefined
          ? live.steering.length === 0
            ? undefined
            : m('span.fm-terminal-composer-hint', t('terminal', 'composerSteering'))
          : m('span.fm-terminal-composer-hint', t('terminal', 'composerQueued')),
        m(
          'button.fm-terminal-composer-send',
          {
            type: 'button',
            disabled: text.trim() === '' || live.queued !== undefined,
            'aria-label': t('terminal', 'composerSend'),
            ...tooltipEvents(() => t('terminal', 'composerSend'), 'above-left'),
            onclick: () => {
              live.composerFocus = true;
              submitComposer(live);
            },
          },
          cornerDownLeftIcon({ size: 14 }),
        ),
      ]),
    ]);
  }

  /**
   * What was sent while the assistant works and is not read yet, above the chat input. Each can be
   * taken back into the input to edit, until the model reads it (task 0355).
   */
  function pendingView(live: LiveTerminal): m.Children {
    const rows = [
      ...live.steering.map((text) => ({ text, steered: true })),
      ...(live.queued === undefined ? [] : [{ text: live.queued, steered: false }]),
    ];
    if (rows.length === 0) return undefined;
    const withdrawable = currentAttrs?.client.assistWithdraw !== undefined;
    return m(
      '.fm-terminal-pending',
      { 'aria-label': t('terminal', 'pendingLabel') },
      rows.map(({ text, steered }) =>
        m('.fm-terminal-pending-row', { key: `${steered}:${text}` }, [
          m('span.fm-terminal-pending-text', text),
          steered && !withdrawable
            ? undefined
            : m(
                'button.fm-terminal-pending-take-back',
                {
                  type: 'button',
                  onclick: () => takeBack(live, text, steered),
                },
                t('terminal', 'takeBack'),
              ),
        ]),
      ),
    );
  }

  /** Moves a message that is not read yet back into the chat input, to edit and send again. */
  function takeBack(live: LiveTerminal, text: string, steered: boolean): void {
    if (!steered) {
      live.queued = undefined;
      putBackInInput(live, text);
      return;
    }
    const withdraw = currentAttrs?.client.assistWithdraw;
    if (withdraw === undefined) return;
    void withdraw(live.assistSession, text).then(
      (taken) => {
        // Already read: the transcript shows it, so there is nothing to take back.
        if (!taken) return;
        const index = live.steering.indexOf(text);
        if (index >= 0) live.steering.splice(index, 1);
        putBackInInput(live, text);
      },
      () => undefined,
    );
  }

  function putBackInInput(live: LiveTerminal, text: string): void {
    live.composer = (live.composer ?? '').trim() === '' ? text : `${live.composer}\n${text}`;
    live.recallIndex = undefined;
    live.composerFocus = true;
    m.redraw();
  }

  /** An action button with its keyboard shortcut shown beside the label. */
  function shortcutButton(label: string, shortcut: string | undefined, onclick: () => void) {
    return m(
      'button.fm-terminal-assist-action',
      {
        type: 'button',
        disabled: shortcut === undefined,
        'aria-keyshortcuts': shortcut,
        onclick,
      },
      [label, shortcut === undefined ? undefined : m('kbd.fm-terminal-kbd', shortcut)],
    );
  }

  /** The label of one context chip. */
  function chipLabel(chip: ContextChip): string {
    switch (chip.id) {
      case 'environment':
        return t('terminal', 'contextEnvironment');
      case 'listing':
        return t('terminal', 'contextListing', { count: String(chip.count ?? 0) });
      case 'selection':
        return t('terminal', 'contextSelection', { count: String(chip.count ?? 0) });
      case 'otherFolder':
        return t('terminal', 'contextOtherFolder');
      case 'blocks':
        return t('terminal', 'contextBlocks', { count: String(chip.count ?? 0) });
      case 'file':
        return t('terminal', 'contextFile', { name: chip.name ?? '' });
    }
  }

  /** What a chip contains, and what clicking it does. The browser shows it after a short delay. */
  function chipTooltip(chip: ContextChip): string {
    const contents =
      chip.id === 'environment'
        ? t('terminal', 'contextEnvironmentDetail')
        : (chip.detail ?? (chip.id === 'blocks' ? t('terminal', 'contextCommandUnavailable') : ''));
    if (chip.id === 'file') return contents;
    const action = chip.removed ? t('terminal', 'contextRestore') : t('terminal', 'contextRemove');
    return contents === '' ? action : `${contents}\n\n${action}`;
  }

  /**
   * What would be sent with the next question, one chip per part. A chip toggles its part off and
   * on; `@path` in the question adds that file. On a narrow bar the pills fold into one button.
   */
  function contextRow(live: LiveTerminal, questionText: string): m.Children {
    const source = assistSource(live);
    const removed = removedFor(live, source);
    const chips = contextChips(source, removed, parseMentions(questionText));
    const included = chips.filter((chip) => !chip.removed).length;
    const pills = m(
      '.fm-terminal-context',
      {
        class: contextOpen ? 'fm-terminal-context--open' : undefined,
        role: 'group',
        'aria-label': t('terminal', 'contextLabel'),
      },
      chips.map((chip) =>
        m(
          'button.fm-terminal-chip',
          {
            type: 'button',
            class: chip.removed ? 'fm-terminal-chip--off' : undefined,
            disabled: chip.id === 'file',
            'aria-pressed': chip.id === 'file' ? undefined : String(!chip.removed),
            'aria-label': `${chipLabel(chip)}. ${chipTooltip(chip)}`,
            ...tooltipEvents(() => chipTooltip(chip), 'above-left'),
            onclick: () => {
              if (chip.id === 'file') return;
              live.touchedChips.add(chip.id);
              if (removed.has(chip.id)) live.removedChips.delete(chip.id);
              else live.removedChips.add(chip.id);
              m.redraw();
            },
          },
          chipLabel(chip),
        ),
      ),
    );
    return m('.fm-terminal-context-wrap', [
      m(
        'button.fm-terminal-context-toggle',
        {
          type: 'button',
          'aria-expanded': String(contextOpen),
          onclick: () => {
            contextOpen = !contextOpen;
            m.redraw();
          },
        },
        t('terminal', 'contextToggle', { count: String(included) }),
      ),
      pills,
    ]);
  }

  /** The help dialog for the terminal assistant: what to type, what is sent, what runs. */
  function helpDialog(): m.Children {
    const close = () => {
      helpOpen = false;
      currentAttrs?.tabKey === undefined
        ? undefined
        : terminals.get(currentAttrs.tabKey)?.terminal.focus();
      m.redraw();
    };
    const items = [
      'helpAsk',
      'helpKeys',
      'helpContext',
      'helpMentions',
      'helpExplainFix',
      'helpFollowUp',
      'helpRun',
      'helpSafety',
    ] as const;
    return m(
      '.fm-terminal-help-backdrop',
      {
        onclick: (event: MouseEvent) => {
          if (event.target === event.currentTarget) close();
        },
      },
      m(
        '.fm-terminal-help-dialog',
        {
          role: 'dialog',
          'aria-modal': 'true',
          'aria-labelledby': 'fm-terminal-help-title',
          tabindex: -1,
          oncreate: ({ dom }: m.VnodeDOM) => (dom as HTMLElement).focus(),
          onkeydown: (event: KeyboardEvent) => {
            if (event.key === 'Escape') {
              event.preventDefault();
              event.stopPropagation();
              close();
            }
          },
        },
        [
          m('h2#fm-terminal-help-title', t('terminal', 'helpTitle')),
          m(
            'ul',
            items.map((item) => m('li', t('terminal', item))),
          ),
          m(
            'button.fm-terminal-help-close',
            { type: 'button', onclick: close },
            t('terminal', 'helpClose'),
          ),
        ],
      ),
    );
  }

  /** The command being edited with Ctrl+E, as a text field. */
  function editField(live: LiveTerminal, value: string): m.Children {
    return m('input.fm-terminal-assist-edit', {
      type: 'text',
      value,
      'aria-label': t('terminal', 'assistInsert'),
      oncreate: ({ dom }: m.VnodeDOM) => (dom as HTMLInputElement).focus(),
      oninput: (event: Event) => {
        editing = (event.target as HTMLInputElement).value;
      },
      onkeydown: (event: KeyboardEvent) => {
        if (event.key === 'Enter' && editing !== undefined) {
          event.preventDefault();
          insertCommand(live, editing);
        } else if (event.key === 'Escape') {
          event.preventDefault();
          editing = undefined;
          live.terminal.focus();
          m.redraw();
        }
      },
    });
  }

  /**
   * "Thinking", or what a long tool call reports, with one, two, then three dots, animated by
   * CSS; the dots keep their room.
   */
  function thinkingStatus(progress: string | undefined): m.Children {
    return m('span.fm-terminal-assist-status.fm-terminal-assist-thinking', { role: 'status' }, [
      progress ?? t('terminal', 'assistBusy').replace(/[….]+$/, ''),
      m('span.fm-dots', { 'aria-hidden': 'true' }, [
        m('span', '.'),
        m('span', '.'),
        m('span', '.'),
      ]),
    ]);
  }

  function commandSummary(shown: CommandSummary): m.Children {
    const text =
      shown.description !== undefined
        ? t('terminal', 'commandDescribed', { text: shown.description })
        : shown.describing
          ? t('terminal', 'commandDescribing')
          : t('terminal', 'commandDescriptionUnavailable');
    return m('p.fm-terminal-assist-description', { role: 'status' }, text);
  }

  function foldedCommand(text: string): m.Children {
    return m('details.fm-terminal-assist-folded', [
      m('summary', [
        m('span.fm-terminal-command-show', t('terminal', 'commandShow')),
        m('span.fm-terminal-command-hide', t('terminal', 'commandHide')),
      ]),
      m('pre.fm-terminal-assist-source', { tabindex: 0 }, [
        m('code.fm-terminal-assist-command', highlightedShell(text)),
      ]),
    ]);
  }

  /** What the assistant waits on: the answer, a command to insert, approve, or its progress. */
  function statusRow(shown: AssistPanel, live: LiveTerminal): m.Children {
    const command = (text: string) => m('code.fm-terminal-assist-command', highlightedShell(text));
    switch (shown.status) {
      case 'busy':
        // Shown in the controls row instead, so the strip does not grow while the model thinks.
        return undefined;
      case 'suggest': {
        const folded = editing === undefined && shown.command.length > LONG_COMMAND_CHARS;
        return m('.fm-terminal-assist-approval', [
          commandSummary(shown),
          folded ? foldedCommand(shown.command) : undefined,
          m('.fm-terminal-assist-row', [
            editing !== undefined
              ? editField(live, editing)
              : folded
                ? undefined
                : command(shown.command),
            m('.fm-terminal-assist-buttons', [
              shortcutButton(t('terminal', 'assistInsert'), 'Enter', () =>
                insertCommand(live, shown.command),
              ),
              shortcutButton(t('terminal', 'assistEdit'), 'Ctrl+E', () => {
                editing = shown.command;
                m.redraw();
              }),
              shortcutButton(t('terminal', 'assistDismiss'), 'Esc', () => rejectAnswer()),
            ]),
          ]),
        ]);
      }
      case 'approve': {
        const canRun = live.markSeen;
        // A long command, or one that runs scripts, is folded below what it does.
        const folded =
          shown.command.length > LONG_COMMAND_CHARS || (shown.effects?.scripts.length ?? 0) > 0;
        return m('.fm-terminal-assist-approval', [
          m('.fm-terminal-assist-explanation', [
            shown.details === undefined
              ? undefined
              : m(
                  'p.fm-terminal-assist-why',
                  t('terminal', 'commandReason', { text: shown.details.explanation }),
                ),
            shown.effects === undefined
              ? undefined
              : m(
                  'ul.fm-terminal-assist-effects',
                  { 'aria-label': t('terminal', 'effectsTitle') },
                  effectLines(shown.effects).map((line) => m('li', line)),
                ),
          ]),
          commandSummary(shown),
          folded ? foldedCommand(shown.command) : undefined,
          m('.fm-terminal-assist-row', [
            folded ? undefined : command(shown.command),
            // The command and its Run / Decline say what is asked; only the exception needs words.
            canRun
              ? undefined
              : m('span.fm-terminal-assist-status', t('terminal', 'assistNeedsBlocks')),
            shown.danger === undefined
              ? undefined
              : m(
                  'span.fm-terminal-assist-status.fm-terminal-assist-danger',
                  t('terminal', 'autoApproveAsks', { reason: dangerText(shown.danger) }),
                ),
            m('.fm-terminal-assist-buttons', [
              shortcutButton(
                canRun ? t('terminal', 'assistRun') : t('terminal', 'assistInsert'),
                'Enter',
                () => {
                  if (canRun) runApproved(live, shown.command);
                  else insertCommand(live, shown.command);
                },
              ),
              shortcutButton(t('terminal', 'assistDecline'), 'Ctrl+C', () =>
                declineApproved(live, shown.command),
              ),
            ]),
          ]),
        ]);
      }
      case 'file':
        return [
          m('.fm-terminal-assist-row', [
            m('span.fm-terminal-assist-status', approvalQuestion(shown.approval)),
            m('.fm-terminal-assist-buttons', [
              shortcutButton(t('fileApproval', 'allow'), 'Enter', () =>
                answerFile(live, shown.approval, 'thisQuestion'),
              ),
              m(
                'button.fm-terminal-assist-action',
                {
                  type: 'button',
                  onclick: () => answerFile(live, shown.approval, 'thisSession'),
                },
                t('fileApproval', 'thisSession'),
              ),
              ...proposalButtons(
                shown.approval,
                (decision) => answerFile(live, shown.approval, decision),
                commandSite(live),
              ),
              shortcutButton(t('terminal', 'assistDecline'), 'Ctrl+C', () =>
                answerFile(live, shown.approval, 'decline'),
              ),
            ]),
          ]),
          approvalBody(shown.approval),
        ];
      case 'running':
        return m('.fm-terminal-assist-row', [
          command(shown.command),
          m('span.fm-terminal-assist-status', t('terminal', 'assistRunning')),
          m('.fm-terminal-assist-buttons', [
            shortcutButton(t('terminal', 'assistStop'), 'Esc', () => {
              live.awaiting = undefined;
              rejectAnswer();
            }),
          ]),
        ]);
    }
  }

  /** Explain is offered once there is output to explain (or when blocks are not tracked). */
  function offerExplain(live: LiveTerminal): boolean {
    return !live.markSeen || live.blocks.blocks.length > 0;
  }

  /** Fix is offered after a failed command (or when blocks are not tracked, so failure is unknown). */
  function offerFix(live: LiveTerminal): boolean {
    if (!live.markSeen) return true;
    const exitCode = live.blocks.blocks.at(-1)?.exitCode;
    return exitCode !== undefined && exitCode !== 0;
  }

  /**
   * The assistant's actions on the status line: what it waits on, Explain / Fix when they apply,
   * and Save as note once there is a conversation.
   */
  function assistActions(
    live: LiveTerminal,
    shown: AssistPanel | undefined,
    chatting: boolean,
  ): m.Children {
    const auto = autoApproveToggle(live);
    if (shown?.status === 'busy') {
      return [
        thinkingStatus(shown.progress),
        shortcutButton(t('terminal', 'assistDismiss'), 'Esc', () => cancelBusy(live)),
        auto,
      ];
    }
    return [
      auto,
      offerExplain(live) && (chatting || live.markSeen)
        ? shortcutButton(t('terminal', 'blockExplain'), chordLabel('E'), () => explain(live))
        : undefined,
      offerFix(live) && (chatting || live.markSeen)
        ? shortcutButton(t('terminal', 'blockFix'), chordLabel('F'), () => fix(live))
        : undefined,
      chatting || live.assistActive
        ? m(
            'button.fm-terminal-status-button',
            {
              type: 'button',
              'aria-label': t('terminal', 'rewindTooltip'),
              ...tooltipEvents(() => t('terminal', 'rewindTooltip'), 'above-left'),
              // Lists the turns that changed files; `/rewind N` puts one back.
              onclick: () => {
                hideTip();
                runAsyncCommand(live, '/rewind', () => rewindFiles(live, ''));
              },
            },
            arrowBackUpIcon({ size: 14 }),
          )
        : undefined,
      currentAttrs?.onSaveAsNote !== undefined && (chatting || live.assistActive)
        ? m(
            'button.fm-terminal-assist-action',
            {
              type: 'button',
              'aria-keyshortcuts': chordLabel('S'),
              ...tooltipEvents(() => t('notes', 'saveAsNoteHelp'), 'above-left'),
              onclick: () => saveAsNote(live),
            },
            [t('notes', 'saveAsNote'), m('kbd.fm-terminal-kbd', chordLabel('S'))],
          )
        : undefined,
    ];
  }

  /** Turns auto-approve on or off for the tab; shown once the assistant was used, or while on. */
  function autoApproveToggle(live: LiveTerminal): m.Children {
    if (!live.autoApprove && !live.assistActive) return undefined;
    return m(
      'button.fm-terminal-assist-action.fm-terminal-assist-toggle',
      {
        type: 'button',
        'aria-pressed': live.autoApprove ? 'true' : 'false',
        class: live.autoApprove ? 'is-on' : '',
        ...tooltipEvents(() => t('terminal', 'autoApproveHelp'), 'above-left'),
        onclick: () => {
          live.autoApprove = !live.autoApprove;
          m.redraw();
        },
      },
      t('terminal', 'autoApprove'),
    );
  }

  /** Ends the tab's shell so the next open starts it with the current integration setting. */
  function restartSession(live: LiveTerminal): void {
    const id = live.sessionId;
    live.sessionId = undefined;
    live.openToken = undefined;
    live.ready = false;
    live.suggestion = undefined;
    live.typed = EMPTY_INPUT;
    live.terminal.reset();
    if (id !== undefined && currentAttrs !== undefined) void currentAttrs.client.close(id);
    m.redraw();
  }

  /** Records the person's answer to the consent prompt; enabling restarts this tab's shell. */
  function chooseShellIntegration(live: LiveTerminal | undefined, choice: 'enabled' | 'disabled') {
    const save = currentAttrs?.onShellIntegrationChoice;
    if (save === undefined) return;
    save(choice).then(
      () => {
        if (choice === 'enabled' && live !== undefined) restartSession(live);
      },
      (error: unknown) => {
        console.error('Saving the command-block choice failed.', error);
      },
    );
  }

  /** Asked once, until answered: explains what changes and lets the person decide. */
  function consentView(attrs: TerminalDrawerAttrs, live: LiveTerminal | undefined): m.Children {
    if (attrs.shellIntegration !== 'unset' || attrs.onShellIntegrationChoice === undefined) {
      return undefined;
    }
    return m(
      '.fm-terminal-consent',
      { role: 'region', 'aria-label': t('terminal', 'consentTitle') },
      [
        m('p.fm-terminal-consent-text', t('terminal', 'consentText')),
        m('.fm-terminal-assist-buttons', [
          shortcutButton(t('terminal', 'consentEnable'), 'Alt+Y', () =>
            chooseShellIntegration(live, 'enabled'),
          ),
          shortcutButton(t('terminal', 'consentDecline'), 'Alt+N', () =>
            chooseShellIntegration(live, 'disabled'),
          ),
        ]),
      ],
    );
  }

  return {
    oninit: ({ attrs }) => {
      currentAttrs = attrs;
      attrs.registerFocus?.(() => {
        const key = currentAttrs?.tabKey;
        const live = key === undefined ? undefined : terminals.get(key);
        if (currentAttrs?.open !== true || live === undefined) return false;
        live.terminal.focus();
        return true;
      });
      attrs.registerInsert?.((text, host) => insertAtPrompt(text, host));
      attrs.registerSaveAsNote?.(() => {
        const key = currentAttrs?.tabKey;
        return saveAsNote(key === undefined ? undefined : terminals.get(key));
      });
      attrs.registerDisposeTab?.((key) => {
        const live = terminals.get(key);
        if (live === undefined) return;
        disposeLive(live);
        terminals.delete(key);
      });
    },
    onremove: () => {
      observer?.disconnect();
      for (const live of terminals.values()) disposeLive(live);
    },
    view: ({ attrs }) => {
      currentAttrs = attrs;
      return m(
        '.fm-terminal-drawer',
        { hidden: !attrs.open, 'aria-label': t('terminal', 'drawer') },
        [
          m('.fm-terminal-resize-handle', {
            onpointerdown: (event: PointerEvent) => {
              const drawer = (event.currentTarget as HTMLElement).parentElement;
              if (drawer === null) return;
              const startY = event.clientY;
              const startHeight = drawer.getBoundingClientRect().height;
              const move = (moveEvent: PointerEvent) => {
                const height = Math.max(
                  120,
                  Math.min(window.innerHeight * 0.8, startHeight + startY - moveEvent.clientY),
                );
                drawer.style.height = `${height}px`;
                attrs.onResize?.(height);
                const live = attrs.tabKey === undefined ? undefined : terminals.get(attrs.tabKey);
                live?.fit.fit();
                if (live?.sessionId !== undefined)
                  void attrs.client.resize(live.sessionId, live.terminal.cols, live.terminal.rows);
              };
              const up = () => {
                window.removeEventListener('pointermove', move);
                window.removeEventListener('pointerup', up);
              };
              window.addEventListener('pointermove', move);
              window.addEventListener('pointerup', up);
            },
          }),
          m(
            'button.fm-terminal-close',
            {
              type: 'button',
              title: t('terminal', 'close'),
              'aria-label': t('terminal', 'close'),
              onclick: () => attrs.onToggle(),
            },
            '×',
          ),
          helpOpen && assistantOn() ? helpDialog() : undefined,
          tip === undefined
            ? undefined
            : m(
                '.fm-terminal-tooltip',
                {
                  role: 'tooltip',
                  class: `fm-terminal-tooltip--${tip.place}`,
                  style: { left: `${tip.x}px`, top: `${tip.y}px` },
                },
                tip.text,
              ),
          attrs.location === undefined
            ? m('.fm-terminal-unavailable', t('terminal', 'selectDirectory'))
            : m('.fm-terminal-host', {
                oncreate: ({ dom }) => {
                  ensure(attrs, dom as HTMLElement);
                  if (typeof ResizeObserver !== 'undefined') {
                    observer = new ResizeObserver(() => ensure(attrs, dom as HTMLElement));
                    observer.observe(dom as HTMLElement);
                  }
                },
                onupdate: ({ dom }) => ensure(attrs, dom as HTMLElement),
              }),
          // Below the output, so the terminal shrinks while the strip has content.
          stripView(attrs),
        ],
      );
    },
  };
};
