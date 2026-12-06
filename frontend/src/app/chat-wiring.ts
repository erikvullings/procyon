import m from 'mithril';
import { toast } from 'mithril-materialized';
import type { FileManagerClient } from '../api/client/file-manager-client';
import {
  attachedChars,
  fileContentAttachment,
  folderListingAttachment,
  MAX_ATTACHED_CHARS,
  selectionAttachment,
} from '../features/chat/chat-context';
import {
  CHAT_IMAGE_MAX_BYTES,
  CHAT_IMAGE_MAX_COUNT,
  encodePastedImage,
  type PastedImage,
} from '../features/chat/chat-image';
import {
  type ChatAttachment,
  type ChatTabEntry,
  canQueueMessage,
  canSendMessage,
  chatFolderPaneId,
  chatPlacementPaneId,
  contextForMessage,
} from '../features/chat/chat-tab-state';
import { dispatchWorkspaceCommand } from '../features/workspace/dispatch-workspace-command';
import { t } from '../i18n';
import type {
  AgentPermissionMode,
  ChatFailure,
  ChatMessage,
  FileApprovalDecision,
  PaneId,
  ThinkingEffort,
  WorkspaceProjection,
} from '../models';
import { activeEditorOf, tabKey } from './shell-helpers';
import type { ShellState } from './shell-state';

export interface ChatCore {
  readonly replaceWorkspace: (next: WorkspaceProjection) => void;
}

/** Opens, drives and closes the chat tabs (task 0324). Replies never prompt for consent. */
const AUTO_TITLE_CHARS = 60;

export function createChatWiring(shellState: ShellState, core: ChatCore) {
  const preparedImageCapability = new WeakMap<FileManagerClient, Promise<boolean | undefined>>();

  /** Start checking vision before the paste. Consume the result once so later pastes refresh it. */
  function prepareImagePaste(client: FileManagerClient): void {
    preparedImageCapability.set(
      client,
      chatAcceptsImages(client).catch(() => undefined),
    );
  }

  function entryOf(key: string): ChatTabEntry | undefined {
    return shellState.chatByTab.get(key);
  }

  /** Opens a chat tab at the placement rule's pane and loads the workspace's conversations. */
  async function openChat(): Promise<void> {
    const workspace = shellState.workspace;
    if (workspace === undefined || shellState.chatOpening) return;
    const targetPaneId = chatPlacementPaneId(
      workspace.paneOrder,
      workspace.activePaneId,
      activeEditorOf(workspace, shellState.editorByTab, workspace.activePaneId) !== undefined,
    );
    const targetPane = workspace.panesById[targetPaneId];
    const activeTab =
      targetPane === undefined ? undefined : targetPane.tabsById[targetPane.activeTabId ?? ''];
    if (activeTab === undefined) return;

    shellState.chatOpening = true;
    try {
      await dispatchWorkspaceCommand(
        shellState.client,
        {
          type: 'addTransientTab',
          workspaceId: workspace.id,
          paneId: targetPaneId,
          location: activeTab.location,
          expectedRevision: workspace.revision,
        },
        (next) => {
          core.replaceWorkspace(next);
          const tabId = next.panesById[targetPaneId]?.activeTabId;
          if (tabId === undefined) return;
          const key = tabKey(targetPaneId, tabId);
          shellState.chatByTab.set(key, {
            key,
            paneId: targetPaneId,
            tabId,
            workspaceId: workspace.id,
            conversations: [],
            images: [],
            messages: [],
            attachments: [],
          });
          m.redraw();
          void loadConversations(shellState.client, key);
        },
      );
    } catch (error: unknown) {
      toast({ html: error instanceof Error ? error.message : t('chat', 'failed') });
    } finally {
      shellState.chatOpening = false;
    }
  }

  /** Reloads the list; opens the newest conversation, or a new one, when none is open. */
  async function loadConversations(client: FileManagerClient, key: string): Promise<void> {
    const entry = entryOf(key);
    if (entry === undefined) return;
    try {
      entry.conversations = await client.listChatConversations(entry.workspaceId);
      const open = entry.conversations.some((summary) => summary.id === entry.conversationId);
      if (!open) {
        const first = entry.conversations[0];
        if (first === undefined) await createConversation(client, key);
        else await selectConversation(client, key, first.id);
      }
    } catch {
      entry.error = t('chat', 'loadFailed');
    }
    m.redraw();
  }

  async function refreshList(client: FileManagerClient, key: string): Promise<void> {
    const entry = entryOf(key);
    if (entry === undefined) return;
    try {
      entry.conversations = await client.listChatConversations(entry.workspaceId);
      m.redraw();
    } catch {
      // The list refreshes on the next open; the reply itself already succeeded or failed.
    }
  }

  async function selectConversation(
    client: FileManagerClient,
    key: string,
    conversationId: string,
  ): Promise<void> {
    const entry = entryOf(key);
    if (entry === undefined) return;
    entry.conversationId = conversationId;
    entry.failure = undefined;
    entry.error = undefined;
    entry.streamedText = undefined;
    try {
      const conversation = await client.getChatConversation(entry.workspaceId, conversationId);
      if (entry.conversationId !== conversationId) return;
      entry.messages = [...conversation.messages];
      // The effort the conversation was last asked with (task 0361).
      entry.thinking = conversation.thinking ?? undefined;
      // A conversation that ends on the person's message lost its reply (the app closed or crashed
      // while it was written): say so, and offer Retry, instead of leaving it looking unanswered.
      if (lastIsPersonsMessage(entry) && entry.pendingRequestId === undefined) {
        entry.error = t('chat', 'interrupted');
      }
    } catch {
      if (entry.conversationId === conversationId) entry.error = t('chat', 'loadFailed');
    }
    m.redraw();
  }

  /** Starts an empty conversation and makes it the open one. */
  async function createConversation(client: FileManagerClient, key: string): Promise<void> {
    const entry = entryOf(key);
    if (entry === undefined) return;
    try {
      const conversation = await client.createChatConversation(entry.workspaceId);
      entry.conversations = [
        { id: conversation.id, title: '', updatedAt: conversation.updatedAt, messageCount: 0 },
        ...entry.conversations,
      ];
      entry.conversationId = conversation.id;
      entry.messages = [];
      entry.thinking = undefined;
      entry.failure = undefined;
      entry.error = undefined;
    } catch {
      entry.error = t('chat', 'loadFailed');
    }
    m.redraw();
  }

  async function renameConversation(
    client: FileManagerClient,
    key: string,
    conversationId: string,
    title: string,
  ): Promise<void> {
    const entry = entryOf(key);
    if (entry === undefined) return;
    try {
      const renamed = await client.renameChatConversation(entry.workspaceId, conversationId, title);
      entry.conversations = entry.conversations.map((summary) =>
        summary.id === conversationId ? { ...summary, title: renamed.title } : summary,
      );
    } catch {
      entry.error = t('chat', 'loadFailed');
    }
    m.redraw();
  }

  /**
   * Starts a new conversation with the first `keep` messages of the open one and opens it
   * (task 0359); the original stays as it was.
   */
  async function forkConversation(
    client: FileManagerClient,
    key: string,
    keep: number,
  ): Promise<void> {
    const entry = entryOf(key);
    const from = entry?.conversationId;
    if (entry === undefined || from === undefined || entry.pendingRequestId !== undefined) return;
    try {
      const fork = await client.forkChatConversation(entry.workspaceId, from, keep);
      entry.conversations = [
        {
          id: fork.id,
          title: fork.title,
          updatedAt: fork.updatedAt,
          messageCount: fork.messages.length,
        },
        ...entry.conversations,
      ];
      entry.conversationId = fork.id;
      entry.messages = [...fork.messages];
      entry.thinking = fork.thinking ?? undefined;
      entry.failure = undefined;
      entry.error = undefined;
      entry.streamedText = undefined;
    } catch {
      entry.error = t('chat', 'forkFailed');
    }
    m.redraw();
  }

  /** The skills the "/" menu offers: those of the folder the chat follows, loaded once per folder. */
  async function loadMenu(client: FileManagerClient, key: string): Promise<void> {
    const entry = entryOf(key);
    const folder = folderOf(key)?.view?.location?.uri;
    // Listed once per folder; the person's own skills are listed even without one ("" for none).
    const listedFor = folder ?? '';
    if (entry === undefined || entry.skillsFolder === listedFor) return;
    entry.skillsFolder = listedFor;
    try {
      const skills = await client.chatSkills(folder);
      entry.skills = skills.map((skill) => ({ name: skill.name, description: skill.description }));
    } catch {
      entry.skills = [];
    }
    try {
      entry.files = folder === undefined ? [] : (await client.chatFiles(folder)).files.slice();
    } catch {
      entry.files = [];
    }
    m.redraw();
  }

  /**
   * Drops the messages from `keep` on in the open conversation, in place: the conversation keeps its
   * id and the messages before the point.
   */
  async function rewindConversation(
    client: FileManagerClient,
    key: string,
    keep: number,
  ): Promise<void> {
    const entry = entryOf(key);
    const id = entry?.conversationId;
    if (entry === undefined || id === undefined || entry.pendingRequestId !== undefined) return;
    // The files the assistant changed after this point go back too (task 0397).
    const keptFiles = await rewindAssistantFiles(client, key, id, entry.messages, keep);
    try {
      const rewound = await client.rewindChatConversation(entry.workspaceId, id, keep);
      entry.conversations = entry.conversations.map((summary) =>
        summary.id === id
          ? {
              ...summary,
              updatedAt: rewound.updatedAt,
              messageCount: rewound.messages.length,
            }
          : summary,
      );
      entry.messages = [...rewound.messages];
      entry.failure = undefined;
      entry.error = undefined;
      entry.partialReply = undefined;
      entry.streamedText = undefined;
      if (keptFiles.length > 0) {
        entry.error = t('chat', 'rewindFilesKept', { files: keptFiles.join(', ') });
      }
    } catch {
      entry.error = t('chat', 'rewindFailed');
    }
    m.redraw();
  }

  /**
   * Puts back the files the assistant changed in the questions from message `keep` on. Returns the
   * files left alone because they were edited since: nothing is written then, so later edits are
   * never overwritten. Without a followed folder or recorded changes it does nothing.
   */
  async function rewindAssistantFiles(
    client: FileManagerClient,
    key: string,
    conversationId: string,
    messages: readonly ChatMessage[],
    keep: number,
  ): Promise<readonly string[]> {
    const folder = folderOf(key)?.view?.location?.uri;
    if (folder === undefined) return [];
    try {
      const turns = await client.listAgentCheckpoints(conversationId);
      const removed = new Set(
        messages
          .slice(keep)
          .filter((message) => message.role === 'user')
          .map((message) => message.content),
      );
      // A turn is named by its question; when one was asked twice the latest is meant.
      const matching = turns.filter((turn) => removed.has(turn.question));
      const first = Math.min(
        ...[...removed].flatMap((question) =>
          matching
            .filter((turn) => turn.question === question)
            .map((turn) => turn.turn)
            .slice(-1),
        ),
      );
      if (!Number.isFinite(first)) return [];
      const report = await client.rewindAgentFiles({
        key: conversationId,
        folder,
        turn: first,
        force: false,
      });
      return [...report.conflicts, ...report.failed].map((problem) => problem.path);
    } catch {
      return [];
    }
  }

  async function deleteConversation(
    client: FileManagerClient,
    key: string,
    conversationId: string,
  ): Promise<void> {
    const entry = entryOf(key);
    if (entry === undefined) return;
    try {
      await client.deleteChatConversation(entry.workspaceId, conversationId);
    } catch {
      entry.error = t('chat', 'loadFailed');
      m.redraw();
      return;
    }
    entry.conversations = entry.conversations.filter((summary) => summary.id !== conversationId);
    if (entry.conversationId === conversationId) {
      entry.conversationId = undefined;
      const next = entry.conversations[0];
      if (next === undefined) await createConversation(client, key);
      else await selectConversation(client, key, next.id);
    }
    m.redraw();
  }

  /**
   * Sends the person's message with the attached context, and streams the reply. The message is
   * shown at once; a reply that was stopped, or superseded, is ignored.
   */
  async function send(
    client: FileManagerClient,
    key: string,
    draft: string,
    skill?: string,
  ): Promise<void> {
    const entry = entryOf(key);
    if (entry === undefined) return;
    // While a reply is written the message waits for its end, as in the terminal's chat.
    if (canQueueMessage(entry, draft)) {
      entry.queued = { content: draft.trim(), ...(skill === undefined ? {} : { skill }) };
      m.redraw();
      return;
    }
    if (!canSendMessage(entry, draft)) return;
    const content = draft.trim();
    const context = contextForMessage(entry.attachments);
    entry.messages = [...entry.messages, { role: 'user', content, context }];
    await streamReply(client, key, {
      content,
      context,
      retry: false,
      ...(skill === undefined ? {} : { skill }),
    });
  }

  /** Hands a queued message back to the field (Esc), so it is not sent after the reply. */
  function takeBackQueued(key: string): void {
    const entry = entryOf(key);
    if (entry?.queued === undefined) return;
    entry.restoredDraft = entry.queued.content;
    entry.queued = undefined;
    m.redraw();
  }

  /** Asks again for the reply to the last message, after a failure. The message is not saved twice. */
  async function retry(client: FileManagerClient, key: string): Promise<void> {
    const entry = entryOf(key);
    if (entry === undefined || entry.pendingRequestId !== undefined) return;
    if (
      entry.conversationId === undefined ||
      entry.pendingImagePastes ||
      !lastIsPersonsMessage(entry)
    )
      return;
    await streamReply(client, key, { content: '', context: undefined, retry: true });
  }

  /**
   * The backend titles an untitled chat from its first message once it saves it; a long agent reply
   * would leave the header on "Untitled chat" until it ends, so show the same title right away. The
   * list refresh after the reply replaces it with the stored one.
   */
  function titleFromFirstMessage(
    entry: ChatTabEntry,
    conversationId: string,
    content: string,
  ): void {
    const title = Array.from(content.split('\n')[0] ?? '')
      .slice(0, AUTO_TITLE_CHARS)
      .join('');
    if (title === '') return;
    entry.conversations = entry.conversations.map((summary) =>
      summary.id === conversationId && summary.title === '' ? { ...summary, title } : summary,
    );
  }

  /** Streams one reply. On failure the person's message stays, with the attachments and images
   * restored and any partial reply kept on screen. */
  async function streamReply(
    client: FileManagerClient,
    key: string,
    request: {
      content: string;
      context: string | null | undefined;
      retry: boolean;
      skill?: string | undefined;
    },
  ): Promise<void> {
    const entry = entryOf(key);
    const conversationId = entry?.conversationId;
    if (entry === undefined || conversationId === undefined) return;
    const attached = entry.attachments;
    const images = entry.images;
    const requestId = crypto.randomUUID();
    const isCurrent = (): boolean => entry.pendingRequestId === requestId;
    const finish = (): void => {
      entry.pendingRequestId = undefined;
      entry.streamedText = undefined;
      entry.progress = undefined;
      // Nothing can be answered once the reply is over.
      entry.approvals = undefined;
    };
    // The folder the tools may look into is read when the request is made, never remembered.
    const toolsFolder = folderOf(key)?.view?.location?.uri;
    entry.attachments = [];
    entry.images = [];
    entry.steps = [];
    entry.approvals = undefined;
    entry.changes = undefined;
    entry.pendingRequestId = requestId;
    if (!request.retry) titleFromFirstMessage(entry, conversationId, request.content);
    entry.streamedText = undefined;
    entry.partialReply = undefined;
    entry.failure = undefined;
    entry.error = undefined;
    m.redraw();
    try {
      await client.streamChatReply(
        {
          requestId,
          workspaceId: entry.workspaceId,
          conversationId,
          content: request.content,
          context: request.context ?? null,
          retry: request.retry,
          ...(toolsFolder === undefined ? {} : { toolsFolder }),
          ...(request.skill === undefined ? {} : { skill: request.skill }),
          ...(entry.thinking === undefined ? {} : { thinking: entry.thinking }),
          // Reading public pages is on unless the setting turns it off (task 0363).
          ...((shellState.currentSettings?.assistantWebAccess ?? true) ? { allowWeb: true } : {}),
          // Creating and editing files in that folder, each after approval, follows the same
          // setting as the terminal assistant (task 0371).
          ...(toolsFolder !== undefined &&
          (shellState.currentSettings?.terminalAllowFileWrites ?? true)
            ? {
                allowFileWrites: true,
                ...(entry.autoApprove === true ? { autoApprove: true } : {}),
              }
            : {}),
          ...(toolsFolder !== undefined && entry.permissionMode !== undefined
            ? { permissionMode: entry.permissionMode }
            : {}),
          ...(images.length > 0
            ? { images: images.map(({ data, mediaType }) => ({ data, mediaType })) }
            : {}),
        },
        (event) => {
          if (!isCurrent()) return;
          // A report of a long tool call lasts until the next event.
          entry.progress = event.type === 'progress' ? event.text : undefined;
          if (event.type === 'delta') {
            entry.streamedText = (entry.streamedText ?? '') + event.text;
          } else if (event.type === 'step') {
            entry.steps = [...(entry.steps ?? []), event.text];
          } else if (event.type === 'approval') {
            entry.approvals = [...(entry.approvals ?? []), event.approval];
          } else if (event.type === 'fileChanged') {
            const { path, diff, added, removed, created } = event;
            entry.changes = [...(entry.changes ?? []), { path, diff, added, removed, created }];
          } else if (event.type === 'noteProposal') {
            // The same review as the terminal assistant's: nothing is saved unless they save it.
            const { path, draft } = event.proposal;
            void shellState.notesController?.showProposal({
              ...(path == null ? {} : { path }),
              draft,
            });
          } else if (event.type === 'done') {
            entry.messages = [
              ...entry.messages,
              {
                role: 'assistant',
                content: event.text,
                context: null,
                ...(entry.steps !== undefined && entry.steps.length > 0
                  ? { steps: entry.steps }
                  : {}),
              },
            ];
            // They now belong to the reply, which shows them.
            entry.steps = [];
            finish();
          } else if (event.type === 'failed') {
            entry.failure = event.reason;
            entry.partialReply = entry.streamedText;
            // Keep the attached context and images so the person can send again without re-adding.
            entry.attachments = attached;
            entry.images = images;
            entry.error = t('chat', failureKey(event.reason));
            finish();
          }
          m.redraw();
        },
      );
    } catch {
      if (isCurrent()) {
        entry.error = t('chat', 'failed');
        entry.partialReply = entry.streamedText;
        entry.attachments = attached;
        entry.images = images;
      }
    } finally {
      if (isCurrent()) finish();
      // A message written meanwhile goes out after a reply that ended well; after a failure or a
      // stop it returns to the field, to be sent or changed.
      const waiting = entry.queued;
      if (waiting !== undefined) {
        entry.queued = undefined;
        if (entry.failure === undefined && entry.error === undefined) {
          void send(client, key, waiting.content, waiting.skill);
        } else {
          entry.restoredDraft = waiting.content;
        }
      }
      m.redraw();
      void refreshList(client, key);
    }
  }

  function lastIsPersonsMessage(entry: ChatTabEntry): boolean {
    return entry.messages[entry.messages.length - 1]?.role === 'user';
  }

  /** Turns the read-only tools on or off for this chat tab. */
  /** Chooses a chat's thinking effort; `undefined` uses the chat role's default (task 0361). */
  function setThinking(key: string, effort: ThinkingEffort | undefined): void {
    const entry = entryOf(key);
    if (entry === undefined) return;
    entry.thinking = effort;
    m.redraw();
  }

  /** Chooses a chat's permission mode; `undefined` uses the settings' default (task 0391). */
  function setPermissionMode(key: string, mode: AgentPermissionMode | undefined): void {
    const entry = entryOf(key);
    if (entry === undefined) return;
    entry.permissionMode = mode;
    m.redraw();
  }

  /** Writes the model's file changes without asking, or asks again (task 0371). */
  function toggleAutoApprove(key: string): void {
    const entry = entryOf(key);
    if (entry === undefined) return;
    entry.autoApprove = entry.autoApprove !== true;
    m.redraw();
  }

  /** Answers a file change the reply waits for; the reply goes on once the backend has it. */
  function approve(
    client: FileManagerClient,
    key: string,
    id: string,
    decision: FileApprovalDecision,
  ): void {
    const entry = entryOf(key);
    if (entry === undefined) return;
    const owner = entry.pendingRequestId;
    if (owner === undefined) return;
    const asked = entry.approvals?.find((approval) => approval.id === id);
    entry.approvals = entry.approvals?.filter((approval) => approval.id !== id);
    m.redraw();
    // A failed call leaves the reply waiting, so the card comes back; a `false` answer means the
    // reply is over and there is nothing left to answer.
    void client.decideFileApproval({ id, owner, decision }).catch(() => {
      if (asked !== undefined && entry.pendingRequestId !== undefined) {
        entry.approvals = [...(entry.approvals ?? []), asked];
        m.redraw();
      }
    });
  }

  /** Stops the reply in flight. The person's message stays; no reply is saved. */
  function stop(client: FileManagerClient, key: string): void {
    const entry = entryOf(key);
    const requestId = entry?.pendingRequestId;
    if (entry === undefined || requestId === undefined) return;
    entry.progress = undefined;
    entry.pendingRequestId = undefined;
    entry.streamedText = undefined;
    // What was written meanwhile is not sent after a stopped reply; it goes back to the field.
    if (entry.queued !== undefined) {
      entry.restoredDraft = entry.queued.content;
      entry.queued = undefined;
    }
    m.redraw();
    void client.cancelChatReply(requestId).catch(() => undefined);
  }

  /** Adds an attachment unless the context of the next message would exceed the limit. */
  function addAttachment(entry: ChatTabEntry, attachment: ChatAttachment): boolean {
    if (attachedChars(entry.attachments) + attachment.text.length > MAX_ATTACHED_CHARS) {
      toast({ html: t('chat', 'contextTooLarge') });
      return false;
    }
    entry.attachments = [...entry.attachments, attachment];
    m.redraw();
    return true;
  }

  /** Text for the draft: the folder pane's current listing. The caller inserts it at the caret. */
  function attachFolder(key: string): ChatAttachment | undefined {
    const found = folderOf(key);
    if (found === undefined) return undefined;
    const { view } = found;
    if (view?.location === undefined) {
      toast({ html: t('chat', 'noFolder') });
      return undefined;
    }
    return textFitting(
      folderListingAttachment(crypto.randomUUID(), view.location.uri, view.entries),
    );
  }

  /** Text for the draft: the selected entries of the folder pane. The caller inserts it. */
  function attachSelection(key: string): ChatAttachment | undefined {
    const found = folderOf(key);
    if (found === undefined) return undefined;
    const { folderKey, view } = found;
    const selected = new Set(shellState.selections.get(folderKey)?.selectedEntryIds ?? []);
    const entries = (view?.entries ?? []).filter((item) => selected.has(item.id));
    if (view?.location === undefined || entries.length === 0) {
      toast({ html: t('chat', 'noSelection') });
      return undefined;
    }
    return textFitting(selectionAttachment(crypto.randomUUID(), view.location.uri, entries));
  }

  /** Inserted text must fit the context limit like any attachment; otherwise the person is told. */
  function textFitting(attachment: ChatAttachment): ChatAttachment | undefined {
    if (attachment.text.length > MAX_ATTACHED_CHARS) {
      toast({ html: t('chat', 'contextTooLarge') });
      return undefined;
    }
    return attachment;
  }

  /** The contents of the one file selected in the folder pane, read only on this request. */
  async function attachFileContents(client: FileManagerClient, key: string): Promise<void> {
    const found = folderOf(key);
    if (found === undefined) return;
    const { entry, folderKey, view } = found;
    const selected = new Set(shellState.selections.get(folderKey)?.selectedEntryIds ?? []);
    const files = (view?.entries ?? []).filter(
      (item) => selected.has(item.id) && item.kind === 'file',
    );
    const target = files.length === 1 ? files[0] : undefined;
    if (target === undefined) {
      toast({ html: t('chat', 'oneFileOnly') });
      return;
    }
    try {
      const file = await client.loadEditableFile({ location: target.location });
      addAttachment(
        entry,
        fileContentAttachment(crypto.randomUUID(), target.name, file.size, file.content),
      );
    } catch {
      toast({ html: t('chat', 'attachFailed') });
    }
    m.redraw();
  }

  /** Whether the chat endpoint is marked as accepting images in Settings. */
  async function chatAcceptsImages(client: FileManagerClient): Promise<boolean> {
    const roles = await client.listLlmRoles();
    const profileId = roles.chat?.profileId;
    if (profileId === undefined) return false;
    const profile = (await client.listLlmProfiles()).find(
      (candidate) => candidate.id === profileId,
    );
    return profile?.capabilities.includes('vision') ?? false;
  }

  /** Adds pasted images to the next message, when the chat endpoint accepts them. */
  async function pasteImages(client: FileManagerClient, key: string, files: Blob[]): Promise<void> {
    const entry = entryOf(key);
    if (entry === undefined || files.length === 0 || entry.pendingRequestId !== undefined) return;
    const conversationId = entry.conversationId;
    try {
      entry.pendingImagePastes = (entry.pendingImagePastes ?? 0) + 1;
      const prepared = preparedImageCapability.get(client);
      preparedImageCapability.delete(client);
      if (!((await prepared) ?? (await chatAcceptsImages(client)))) {
        toast({ html: t('chat', 'imagesNotSupported') });
        return;
      }
      if (entry.images.length + files.length > CHAT_IMAGE_MAX_COUNT) {
        toast({ html: t('chat', 'imageLimit') });
        return;
      }
      const encoded: PastedImage[] = [];
      for (const file of files) {
        encoded.push(await encodePastedImage(file, crypto.randomUUID()));
      }
      if (entryOf(key) !== entry || entry.conversationId !== conversationId) return;
      // Another paste may have finished decoding in the meantime.
      const images = [...entry.images, ...encoded];
      if (images.length > CHAT_IMAGE_MAX_COUNT) {
        toast({ html: t('chat', 'imageLimit') });
        return;
      }
      const bytes = images.reduce((total, { data }) => {
        const padding = data.endsWith('==') ? 2 : Number(data.endsWith('='));
        return total + (data.length * 3) / 4 - padding;
      }, 0);
      if (bytes > CHAT_IMAGE_MAX_BYTES) {
        toast({ html: t('chat', 'contextTooLarge') });
        return;
      }
      entry.images = images;
    } catch {
      toast({ html: t('chat', 'imageFailed') });
    } finally {
      entry.pendingImagePastes = (entry.pendingImagePastes ?? 1) - 1;
      m.redraw();
    }
  }

  function removeImage(key: string, imageId: string): void {
    const entry = entryOf(key);
    if (entry === undefined) return;
    entry.images = entry.images.filter((image) => image.id !== imageId);
    m.redraw();
  }

  function detach(key: string, attachmentId: string): void {
    const entry = entryOf(key);
    if (entry === undefined) return;
    entry.attachments = entry.attachments.filter((attachment) => attachment.id !== attachmentId);
    m.redraw();
  }

  /** The folder pane is the other pane of the workspace; its active tab supplies the listing. */
  function folderOf(key: string) {
    const entry = entryOf(key);
    const workspace = shellState.workspace;
    if (entry === undefined || workspace === undefined) return undefined;
    const folderPaneId: PaneId | undefined = chatFolderPaneId(workspace.paneOrder, entry.paneId);
    const folderPane = folderPaneId === undefined ? undefined : workspace.panesById[folderPaneId];
    const folderTabId = folderPane?.activeTabId;
    if (folderPaneId === undefined || folderTabId === undefined) return undefined;
    const folderKey = tabKey(folderPaneId, folderTabId);
    return { entry, folderKey, view: shellState.directories.get(folderKey) };
  }

  /** Whether the other pane shows a folder that can be attached. */
  function folderAvailable(key: string): boolean {
    return folderOf(key)?.view?.location !== undefined;
  }

  /** The folder the chat follows, as a readable path: the other pane's active folder. */
  function followedFolder(key: string): string | undefined {
    const uri = folderOf(key)?.view?.location?.uri;
    if (uri === undefined) return undefined;
    const path = uri.replace(/^file:\/\//, '');
    try {
      return decodeURIComponent(path);
    } catch {
      return path;
    }
  }

  /** What the folder pane has selected, for the attach commands. */
  function folderSelection(key: string): FolderSelection {
    const found = folderOf(key);
    if (found === undefined) return { selected: 0, selectedFiles: 0 };
    const selectedIds = new Set(shellState.selections.get(found.folderKey)?.selectedEntryIds ?? []);
    const chosen = (found.view?.entries ?? []).filter((item) => selectedIds.has(item.id));
    const files = chosen.filter((item) => item.kind === 'file');
    return { selected: chosen.length, selectedFiles: files.length };
  }

  /** Forgets a closed chat tab; a reply still in flight is stopped. */
  function forget(client: FileManagerClient, key: string): void {
    const pending = entryOf(key)?.pendingRequestId;
    shellState.chatByTab.delete(key);
    if (pending !== undefined) void client.cancelChatReply(pending).catch(() => undefined);
  }

  return {
    openChat,
    select: (client: FileManagerClient, key: string, id: string) =>
      void selectConversation(client, key, id),
    newConversation: (client: FileManagerClient, key: string) =>
      void createConversation(client, key),
    rename: (client: FileManagerClient, key: string, id: string, title: string) =>
      void renameConversation(client, key, id, title),
    remove: (client: FileManagerClient, key: string, id: string) =>
      void deleteConversation(client, key, id),
    fork: (client: FileManagerClient, key: string, keep: number) =>
      void forkConversation(client, key, keep),
    rewind: (client: FileManagerClient, key: string, keep: number) =>
      void rewindConversation(client, key, keep),
    send: (client: FileManagerClient, key: string, draft: string, skill?: string) =>
      void send(client, key, draft, skill),
    loadMenu: (client: FileManagerClient, key: string) => void loadMenu(client, key),
    retry: (client: FileManagerClient, key: string) => void retry(client, key),
    stop,
    approve: (client: FileManagerClient, key: string, id: string, decision: FileApprovalDecision) =>
      approve(client, key, id, decision),
    attachFolder,
    toggleAutoApprove,
    setThinking,
    setPermissionMode,
    takeBackQueued,
    attachSelection,
    attachFileContents: (client: FileManagerClient, key: string) =>
      void attachFileContents(client, key),
    detach,
    prepareImagePaste,
    pasteImages,
    removeImage,
    folderAvailable,
    followedFolder,
    folderSelection,
    forget,
  };
}

/** What the other pane has selected, for enabling the attach commands. */
export interface FolderSelection {
  readonly selected: number;
  readonly selectedFiles: number;
}

/** Keys of the messages that explain a failed reply. */
type ChatFailureKey =
  | 'consentRequired'
  | 'roleNotAssigned'
  | 'invalidRequest'
  | 'notFound'
  | 'imagesNotSupported'
  | 'timeout'
  | 'replyCutOff'
  | 'noText'
  | 'failed';

/** The i18n key that explains a failed reply. */
function failureKey(reason: ChatFailure): ChatFailureKey {
  switch (reason) {
    case 'consentRequired':
      return 'consentRequired';
    case 'roleNotAssigned':
      return 'roleNotAssigned';
    case 'invalidRequest':
      return 'invalidRequest';
    case 'notFound':
      return 'notFound';
    case 'imagesNotSupported':
      return 'imagesNotSupported';
    case 'timeout':
      return 'timeout';
    case 'replyCutOff':
      return 'replyCutOff';
    case 'empty':
      return 'noText';
    default:
      return 'failed';
  }
}
