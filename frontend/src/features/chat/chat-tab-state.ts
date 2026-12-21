import type {
  AgentPermissionMode,
  ChatConversationSummary,
  ChatFailure,
  ChatMessage,
  FileApproval,
  PaneId,
  TabId,
  ThinkingEffort,
} from '../../models';
import { CHAT_IMAGE_MAX_COUNT, type PastedImage } from './chat-image';

/** Read-only material the person attached to the next message. `text` is exactly what is sent. */
export interface ChatAttachment {
  readonly id: string;
  /** What was attached; a file's contents need the single-use guard in the attach command. */
  readonly kind: 'folder' | 'selection' | 'file';
  /** Short name shown in the pill. */
  readonly label: string;
  readonly text: string;
}

/** A file a reply changed after approval, to show what happened (task 0371). */
export interface ChatFileChange {
  readonly path: string;
  readonly diff: string;
  readonly added: number;
  readonly removed: number;
  readonly created: boolean;
}

/** A chat tab (task 0324). Conversations and messages are mirrored from the backend. */
export interface ChatTabEntry {
  key: string;
  paneId: PaneId;
  tabId: TabId;
  readonly workspaceId: string;
  conversations: ChatConversationSummary[];
  conversationId?: string | undefined;
  /** The paths under the followed folder, for the "@" menu (task 0377). */
  files?: string[] | undefined;
  /** The skills the "/" menu offers, and the folder they were listed for (task 0377). */
  skills?: { name: string; description: string }[] | undefined;
  skillsFolder?: string | undefined;
  messages: ChatMessage[];
  attachments: ChatAttachment[];
  /** Images pasted for the next message; sent with it, never saved in the conversation. */
  images: PastedImage[];
  pendingImagePastes?: number | undefined;
  /**
   * Whether the changes the model makes to files are written without asking (task 0371), like the
   * terminal's auto-approve. Off until the person turns it on.
   */
  autoApprove?: boolean | undefined;
  /** The thinking effort chosen for this chat (task 0361); unset uses the chat role's default. */
  thinking?: ThinkingEffort | undefined;
  /** The permission mode chosen for this chat (task 0391); unset uses the settings' default. */
  permissionMode?: AgentPermissionMode | undefined;
  /** What the tools looked up for the reply in progress, or the last reply; shown as pills. */
  steps?: string[] | undefined;
  /** What a long tool call of the reply in progress is doing now, such as a summary's part. */
  progress?: string | undefined;
  /** File changes the reply in progress waits for the person to approve (task 0371). */
  approvals?: FileApproval[] | undefined;
  /** The choices of the question the last reply asked (`ask_person`, task 0472), as buttons. */
  questionOptions?: string[] | undefined;
  /** Files the reply changed after approval, as diffs; kept until the next message. */
  changes?: ChatFileChange[] | undefined;
  pendingRequestId?: string | undefined;
  /** A message written while a reply was being made: sent once that reply is done (like the terminal's). */
  queued?: { readonly content: string; readonly skill?: string | undefined } | undefined;
  /** A queued message handed back to the field, because it will not be sent after all. */
  restoredDraft?: string | undefined;
  streamedText?: string | undefined;
  /** The text a failed reply had streamed before it stopped; kept on screen for the person. */
  partialReply?: string | undefined;
  /** Why the last reply failed; drives the message and the link to Settings. */
  failure?: ChatFailure | undefined;
  error?: string | undefined;
}

/**
 * Where a new chat opens (task 0321 rule): beside the editor when the active pane shows one, in the
 * active pane otherwise.
 */
export function chatPlacementPaneId(
  paneOrder: readonly PaneId[],
  activePaneId: PaneId,
  activePaneShowsEditor: boolean,
): PaneId {
  if (!activePaneShowsEditor) return activePaneId;
  return paneOrder.find((candidate) => candidate !== activePaneId) ?? activePaneId;
}

/** The pane whose folder a chat can attach: the other pane, when there is one. */
export function chatFolderPaneId(
  paneOrder: readonly PaneId[],
  chatPaneId: PaneId,
): PaneId | undefined {
  return paneOrder.find((candidate) => candidate !== chatPaneId);
}

/** The context sent with the next message: every attachment, in order; `null` when none. */
export function contextForMessage(attachments: readonly ChatAttachment[]): string | null {
  return attachments.length === 0
    ? null
    : attachments.map((attachment) => attachment.text).join('\n\n');
}

/** Pastes this long (lines or characters) show as a placeholder; shorter ones go in as typed. */
export const PASTE_PLACEHOLDER_MIN_LINES = 4;
export const PASTE_PLACEHOLDER_MIN_CHARS = 400;

/** A long paste held back behind its placeholder in the draft until the message is sent. */
export interface PastedText {
  readonly placeholder: string;
  readonly text: string;
}

export function isLongPaste(text: string): boolean {
  return (
    text.split('\n').length >= PASTE_PLACEHOLDER_MIN_LINES ||
    text.length >= PASTE_PLACEHOLDER_MIN_CHARS
  );
}

/** The placeholder shown in the draft for a paste, numbered so two pastes never collide. */
export function pastePlaceholder(text: string, number: number): string {
  return `[${text.split('\n').length} lines pasted #${number}]`;
}

/** Puts each paste back in place of its placeholder; a placeholder the person deleted is dropped. */
export function expandPastes(draft: string, pastes: readonly PastedText[]): string {
  return pastes.reduce(
    (current, paste) => current.replace(paste.placeholder, () => paste.text),
    draft,
  );
}

/** Whether the person can send now: a conversation is open, the draft is not blank, nothing runs. */
export function canSendMessage(entry: ChatTabEntry, draft: string): boolean {
  return (
    draft.trim() !== '' &&
    !entry.pendingImagePastes &&
    entry.images.length <= CHAT_IMAGE_MAX_COUNT &&
    entry.conversationId !== undefined &&
    entry.pendingRequestId === undefined
  );
}

/** Whether a message written now waits for the reply being made, instead of going out at once. */
export function canQueueMessage(entry: ChatTabEntry, draft: string): boolean {
  return (
    draft.trim() !== '' &&
    !entry.pendingImagePastes &&
    entry.conversationId !== undefined &&
    entry.pendingRequestId !== undefined &&
    entry.queued === undefined
  );
}

/** Whether a failure is fixed in Settings, so the chat links there. */
export function failureNeedsSettings(failure: ChatFailure | undefined): boolean {
  return failure === 'consentRequired' || failure === 'roleNotAssigned';
}

/** One line of the tool-call list: what was done, and how many times in a row. */
export interface GroupedStep {
  readonly text: string;
  readonly count: number;
}

/** Collapses identical calls in a row (a long file read in parts) into one line with a count. */
export function groupSteps(steps: readonly string[]): GroupedStep[] {
  const grouped: { text: string; count: number }[] = [];
  for (const text of steps) {
    const last = grouped[grouped.length - 1];
    if (last?.text === text) last.count += 1;
    else grouped.push({ text, count: 1 });
  }
  return grouped;
}
