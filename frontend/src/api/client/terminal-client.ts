import type {
  Location,
  TerminalAssistEvent,
  TerminalAssistFiles,
  TerminalAssistReply,
  TerminalAssistRequest,
  TerminalAssistSkill,
  TerminalSavedSession,
} from '../../models';
import type { SemanticClient } from './semantic-client';

export type TerminalEvent =
  | { readonly type: 'output'; readonly data: number[] }
  | { readonly type: 'exited' };

/**
 * The agent calls the terminal drawer shares with the chat. They live on {@link SemanticClient}
 * and are not repeated on {@link TerminalClient}.
 */
export type TerminalAgentFilesClient = Pick<
  SemanticClient,
  'decideFileApproval' | 'listAgentCheckpoints' | 'rewindAgentFiles'
>;

/**
 * The embedded terminal: PTY sessions plus the terminal assistant (task 0333). `FileManagerClient`
 * exposes it as `terminal`. The browser host reaches a shell on the server over a WebSocket
 * (task 0515), when the server allows it; it has no assistant.
 */
export interface TerminalClient {
  /** `false` where the host has a shell but no terminal assistant (the browser host). */
  readonly hasAssistant?: boolean;
  /** Starts (or reuses) the location's shell. `shellIntegration` wraps zsh and bash with the
   * command-block hooks (task 0333); it only applies when the shell starts. */
  open(
    location: Location,
    columns: number,
    rows: number,
    output: (event: TerminalEvent) => void,
    shellIntegration: boolean,
  ): Promise<string>;
  /** Ends one session, so its shell can restart with different startup settings. */
  close(sessionId: string): Promise<boolean>;
  /**
   * Stops listening to a session whose view is gone; its shell keeps running. Absent where a
   * view holds no connection of its own (the desktop app).
   */
  detach?(sessionId: string): void;
  write(sessionId: string, data: Uint8Array): Promise<void>;
  resize(sessionId: string, columns: number, rows: number): Promise<void>;
  /**
   * Asks the configured chat endpoint about the terminal (task 0333). Nothing is run. With
   * `onEvent`, each finished line of the answer and each step is reported while the model is
   * still writing, and the reply still carries the whole text.
   */
  assist(
    request: TerminalAssistRequest,
    onEvent?: (event: TerminalAssistEvent) => void,
  ): Promise<TerminalAssistReply>;
  /** Forgets one tab's assistant conversation when the tab closes (task 0336). */
  assistClose(sessionId: string): Promise<void>;
  /** Stops the request the tab's assistant is running (ESC while it works). */
  assistCancel?(sessionId: string): Promise<void>;
  /**
   * Gives the running request a message; the model reads it after its current tool calls
   * (task 0355). `false` when it was not queued.
   */
  assistSteer?(sessionId: string, text: string): Promise<boolean>;
  /** Takes back a steered message the model has not read yet; `false` when it was already read. */
  assistWithdraw?(sessionId: string, text: string): Promise<boolean>;
  /** The local shell's own command history, oldest first, for suggestions (task 0333). Local only. */
  shellHistory?(): Promise<string[]>;
  /** The saved assistant sessions, most recent first (`/resume`, task 0354). */
  assistSaved?(): Promise<readonly TerminalSavedSession[]>;
  /** Continues a saved session in this tab's session; `null` when it is gone. */
  assistResume?(savedId: string, sessionId: string): Promise<TerminalSavedSession | null>;
  /**
   * What `command` does, from a model call that sees only the command and the scripts it runs in
   * `workingDirectory`, never the conversation (task 0364); `null` when it failed.
   */
  assistDescribe?(command: string, workingDirectory: string): Promise<string | null>;
  /** Deletes a saved session (`/resume delete`, task 0359); `false` when it was not saved. */
  assistDeleteSaved?(savedId: string): Promise<boolean>;
  /** The person's questions in a session, oldest first (`/fork`, task 0359). */
  assistQuestions?(sessionId: string): Promise<readonly string[]>;
  /**
   * Starts the session `into` with the history of `sessionId` before its `question`-th question
   * (1-based) and returns that question; `null` when there is no such question.
   */
  assistFork?(sessionId: string, question: number, into: string): Promise<string | null>;
  /** The paths under a session's root, for `@` completion (task 0343). */
  assistFiles?(root: string): Promise<TerminalAssistFiles>;
  /** The skills `/` can invoke in a folder: folder skills and notes (task 0343). */
  assistSkills?(workingDirectory: string): Promise<readonly TerminalAssistSkill[]>;
  /** Replaces a session's conversation with a model-written summary (`/compact`). */
  assistCompact?(sessionId: string): Promise<void>;
}
