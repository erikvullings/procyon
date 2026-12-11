import type {
  CommandAssessmentDto,
  CommandDangerKindDto,
  CommandEffectsDto,
  ScriptEffectsDto,
} from '../api/generated/models';
import type { AgentPermissionMode, FileApproval, NoteProposal, ThinkingEffort } from './index';

/**
 * What the backend found out about a shell command (task 0429): its effects, why it still asks in
 * auto-approve mode and whether it is read-only. The UI renders these and decides nothing itself.
 */
export type {
  CommandAssessmentDto as CommandAssessment,
  CommandDangerKindDto as CommandDangerKind,
  CommandEffectsDto as CommandEffects,
  ScriptEffectsDto as ScriptEffects,
};

/** A script file the command runs, as the backend read it from the working folder. */
export interface ScriptText {
  readonly path: string;
  readonly text: string;
  readonly truncated: boolean;
}

export type TerminalAssistKind = 'command' | 'explain' | 'fix' | 'ask';

/** One finished command, with its output as shown on screen. */
export interface TerminalBlockContext {
  readonly command: string;
  readonly exitCode: number;
  readonly output: string;
}

/** What the person lets the assistant see besides the question (task 0336). */
export interface TerminalAssistContext {
  readonly omitEnvironment?: boolean;
  readonly listing?: readonly string[];
  readonly selected?: readonly string[];
  readonly otherFolder?: string;
  readonly blocks?: readonly TerminalBlockContext[];
  readonly files?: readonly string[];
}

/** The outcome of a command the assistant asked to run. */
export interface TerminalToolResult {
  readonly command: string;
  readonly declined?: boolean;
  readonly exitCode?: number;
  readonly output?: string;
}

/** One request to the assistant, as the desktop host receives it. */
export interface TerminalAssistRequest {
  readonly kind: TerminalAssistKind;
  readonly transcript: string;
  readonly request?: string;
  readonly workingDirectory: string;
  readonly shell?: string;
  readonly sessionId?: string;
  readonly context?: TerminalAssistContext;
  readonly toolResult?: TerminalToolResult;
  /** Whether the assistant may offer to create files (the terminal setting). */
  readonly allowFileWrites?: boolean;
  /** Auto-approve mode (task 0356): files are created and edits applied without asking. */
  readonly autoApprove?: boolean;
  /** The active workspace, so `search_notes` may use the notes index (task 0337). */
  readonly workspaceId?: string;
  /** Whether the assistant may read public web pages (task 0363). */
  readonly allowWeb?: boolean;
  /** The session's thinking effort (`/effort`, task 0361); absent uses the chat role's default. */
  readonly thinking?: ThinkingEffort;
  /** The session's permission mode (`/mode`, task 0391); absent uses the settings' default. */
  readonly permissionMode?: AgentPermissionMode;
  /** The session's trusted root: the folder it started in (task 0343). */
  readonly root?: string;
  /** A skill invoked with `/name`; its instructions go with the question (task 0343). */
  readonly skill?: string;
}

/** The paths under a session's root (folders end with `/`), for `@` completion (task 0343). */
export interface TerminalAssistFiles {
  readonly files: readonly string[];
  readonly truncated: boolean;
}

/** A skill `/` can invoke (task 0343). */
export interface TerminalAssistSkill {
  readonly name: string;
  readonly description: string;
  readonly source: 'project' | 'user' | 'note';
}

/** The assistant's answer: text, what it looked at, and a command it asks to run. */
export interface TerminalAssistReply {
  readonly text: string;
  readonly steps?: readonly string[];
  readonly runCommand?: string;
  /** A note the assistant proposes; it is reviewed before anything is saved (task 0337). */
  readonly noteProposal?: NoteProposal;
  /** What `runCommand` does, for the approval (task 0364). */
  readonly runDetails?: TerminalCommandDetails;
}

/** What a command the assistant asks to run does (task 0364). */
export interface TerminalCommandDetails {
  /** The model's explanation: what the command does and why. */
  readonly explanation: string;
  /** Script files the command runs, read from the working folder. */
  readonly scripts?: readonly ScriptText[];
  /** The backend's own reading of the command (task 0429); the terminal renders it. */
  readonly assessment: CommandAssessmentDto;
}

/**
 * Something shown while an answer is written: a finished line of it, a step taken, or what a long
 * tool call is doing now (it lasts until the next event).
 */
export type TerminalAssistEvent =
  | { readonly kind: 'line'; readonly text: string }
  | { readonly kind: 'step'; readonly text: string }
  | { readonly kind: 'progress'; readonly text: string }
  /** A message sent while the assistant worked reached the model (task 0355). */
  | { readonly kind: 'steered'; readonly text: string }
  /**
   * A file change waits for the person (task 0371). The request goes on once they answer through
   * `decideFileApproval`.
   */
  | { readonly kind: 'approval'; readonly approval: FileApproval }
  /** A file the assistant changed or created after approval (task 0367), with its diff. */
  | {
      readonly kind: 'fileChanged';
      readonly path: string;
      readonly diff: string;
      readonly added: number;
      readonly removed: number;
      readonly created: boolean;
    };

/** A saved assistant session, for `/resume` (task 0354). */
export interface TerminalSavedSession {
  readonly id: string;
  /** Its first question, shortened. */
  readonly title: string;
  /** Its folder, as a location URI. */
  readonly folder: string;
  readonly updatedAt: string;
  readonly questions: number;
}
