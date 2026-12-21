import m, { type FactoryComponent, type VnodeDOM } from 'mithril';
import { MaterialBox } from 'mithril-materialized';
import { closeAllMenus, registerMenus } from '../../components/menu-coordinator';
import {
  arrowBackUpIcon,
  arrowBearLeft2Icon,
  boltIcon,
  brainIcon,
  checkIcon,
  chevronRightIcon,
  closeIcon,
  cornerDownLeftIcon,
  fileTextIcon,
  folderOpenIcon,
  listIcon,
  messageCircleIcon,
  pencilIcon,
  playerStopIcon,
  plusIcon,
  refreshIcon,
  settingsIcon,
  tablerBulbIcon,
  tablerCopyIcon,
  trashIcon,
} from '../../components/tabler-icons';
import { tooltip } from '../../components/tooltip';
import { getLocale, t } from '../../i18n';
import type {
  AgentPermissionMode,
  ChatConversationSummary,
  FileApprovalDecision,
  ThinkingEffort,
} from '../../models';
import { THINKING_EFFORTS } from '../../models/llm-profile';
import { AGENT_PERMISSION_MODES } from '../../models/settings';
import { handleTextareaLineKey } from '../../utilities/textarea-line-key';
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
import { safeMarkdownHtml } from '../editor/markdown-preview';
import { diffView, fileApprovalCard } from '../file-approval/file-approval-card';
import { permissionModeLabel } from '../settings/agent-permission-mode';
import { thinkingLabel } from '../settings/llm-role-management';
import { CHAT_IMAGE_MAX_COUNT, type PastedImage, pastedImageFiles } from './chat-image';
import {
  continueList,
  convertTypedBullet,
  type DraftEdit,
  draftToMarkdown,
  markdownToDraft,
} from './chat-input-lists';
import { chatModelName } from './chat-model-name';
import { parseSkillInvocation } from './chat-slash';
import {
  type ChatAttachment,
  type ChatTabEntry,
  canQueueMessage,
  canSendMessage,
  expandPastes,
  failureNeedsSettings,
  groupSteps,
  isLongPaste,
  type PastedText,
  pastePlaceholder,
} from './chat-tab-state';
import { fullDateTime, relativeTime } from './chat-time';
import { RememberLessonForm } from './remember-lesson-form';
import './chat-tab.css';

/** The composer grows to this many pixels, then scrolls. */
const MAX_INPUT_HEIGHT = 200;

/** What the other pane has selected; the attach commands follow it (DESIGN.md "Status bar"). */
export interface ChatFolderSelection {
  readonly selected: number;
  readonly selectedFiles: number;
}

export interface ChatTabAttrs {
  readonly entry: ChatTabEntry;
  /** Whether the other pane shows a folder whose listing can be attached. */
  readonly folderAvailable: boolean;
  /** The folder the chat follows, shown in the status line; absent when the other pane has none. */
  readonly followedFolder?: string | undefined;
  readonly folderSelection: ChatFolderSelection;
  readonly onNew: () => void;
  /** Opens a new tab in the pane; the header offers it after the new-chat control. */
  readonly onNewTab?: () => void;
  readonly onSelect: (conversationId: string) => void;
  readonly onRename: (conversationId: string, title: string) => void;
  readonly onDelete: (conversationId: string) => void;
  /** Starts a new conversation with the first `keep` messages of the open one (task 0359). */
  readonly onFork: (keep: number) => void;
  /** Drops the messages from `keep` on in this conversation, in place; it keeps its id. */
  readonly onRewind: (keep: number) => void;
  /** Sends the message; `skill` is the skill the message starts with, when it names one. */
  readonly onSend: (draft: string, skill?: string) => void;
  /** Hands the message waiting for the reply back to the field (Esc). */
  readonly onTakeBackQueued?: () => void;
  /** Loads the skills the "/" menu offers for the folder the chat follows. */
  readonly onLoadMenu?: () => void;
  readonly onStop: () => void;
  readonly onRetry: () => void;
  /** Answers a file change the reply waits for (task 0371). */
  readonly onApprove: (approvalId: string, decision: FileApprovalDecision) => void;
  /** Writes the model's file changes without asking, or asks again (task 0371). */
  readonly onToggleAutoApprove: () => void;
  /** Chooses this chat's thinking effort; `undefined` goes back to the chat role's default. */
  readonly onThinking: (effort: ThinkingEffort | undefined) => void;
  /** Chooses the chat's permission mode; `undefined` uses the settings' default (task 0391). */
  /** The settings' default mode: what a chat without its own choice runs in, shown on the button. */
  readonly defaultPermissionMode: AgentPermissionMode;
  readonly onPermissionMode: (mode: AgentPermissionMode | undefined) => void;
  /** Returns the listing as text for the draft; the chat inserts it at the caret. */
  readonly onAttachFolder: () => ChatAttachment | undefined;
  /** Returns the selection as text for the draft; the chat inserts it at the caret. */
  readonly onAttachSelection: () => ChatAttachment | undefined;
  /** Attaches the selected file's contents as a pill; at most one per message. */
  readonly onAttachFileContents: () => void;
  readonly onDetach: (attachmentId: string) => void;
  /** Images pasted for the next message. */
  readonly images: readonly PastedImage[];
  readonly onPrepareImagePaste: () => void;
  readonly onPasteImages: (files: Blob[]) => void;
  readonly onRemoveImage: (imageId: string) => void;
  /** Opens the AI settings, where consent and roles are set; absent when Settings is unavailable. */
  readonly onOpenSettings?: () => void;
  /** Whether lessons are learned (`agentLessons`); "Remember this" is unavailable without it. */
  readonly lessonsEnabled?: boolean;
  /** Stores a lesson in the person's own words, optionally about a tool (task 0410). */
  readonly onRemember?: (words: string, tool?: string) => Promise<void>;
}

/**
 * The chat shown in a pane (task 0324): a list of saved conversations, the open conversation, and
 * the read-only context the person attaches. The draft and the rename and delete steps are local UI
 * state only.
 */
export const ChatTab: FactoryComponent<ChatTabAttrs> = () => {
  let draft = '';
  /** The conversation list is folded away until the person opens it. */
  let listOpen = false;
  let modeMenuOpen = false;
  const menuOwner = {};
  const unregisterMenus = registerMenus(menuOwner, () => {
    modeMenuOpen = false;
  });
  let renaming: { readonly id: string; title: string } | undefined;
  let confirmingDelete: string | undefined;
  /** The message whose rewind waits for a second click; rewinding deletes what follows it. */
  let confirmingRewind: number | undefined;
  /** The reply whose "Remember this" form is open. */
  let rememberingIndex: number | undefined;
  let textarea: HTMLTextAreaElement | undefined;
  /** Where the caret goes once a redraw has put the inserted text in the field. */
  let caretAfterRedraw: number | undefined;
  /** Whether the conversation follows new text down; off once the person scrolls up to read. */
  let followReply = true;
  /** The "/" menu: the highlighted entry, and whether the person closed it with Escape. */
  let slashIndex = 0;
  /** Which earlier message the arrow keys recalled (0 = the newest); unset while typing afresh. */
  let recalled: number | undefined;
  /** What was typed before the first recall, restored when the arrows come back past it. */
  let draftBeforeRecall = '';
  let slashDismissed = false;
  /** Where the caret is in the draft, as the menu last saw it; the DOM caret lags a redraw. */
  let composerCaret = 0;
  /** Long pastes held behind placeholders in the draft; they are restored when the message is sent. */
  let pastes: PastedText[] = [];
  let pasteCount = 0;

  /** Copies a message to the clipboard; a refused copy is not reported. */
  const copyText = (text: string): void => {
    void navigator.clipboard?.writeText(text).catch(() => undefined);
  };

  /** A model reply, rendered as Markdown and sanitized; the copy button still copies the source. */
  const reply = (text: string) => m('.fm-chat-markdown', m.trust(safeMarkdownHtml(text)));

  /**
   * The time and actions under a message; they show on hover or focus, as in Claude Code. A question
   * has fork, rewind, edit and copy; a reply has fork and copy.
   */
  const messageActions = (
    attrs: ChatTabAttrs,
    message: ChatTabEntry['messages'][number],
    index: number,
  ) => {
    const pending = attrs.entry.pendingRequestId !== undefined;
    const isQuestion = message.role === 'user';
    const armed = confirmingRewind === index;
    const locale = getLocale();
    const when = message.createdAt ?? undefined;
    return m('.fm-chat-message-actions', [
      when === undefined
        ? undefined
        : tooltip(
            fullDateTime(when, locale),
            m('time.fm-chat-time', { datetime: when }, relativeTime(when, Date.now(), locale)),
          ),
      iconButton(
        t('chat', isQuestion ? 'forkQuestion' : 'forkReply'),
        arrowBearLeft2Icon({ size: 14 }),
        // A question forks from before it; a reply forks up to and with it.
        () => attrs.onFork(isQuestion ? index : index + 1),
        pending,
      ),
      // Rewinding deletes later messages, so the first click only arms it. A question goes back into
      // the draft to send again; a reply stays in place.
      isQuestion
        ? iconButton(
            t('chat', armed ? 'confirmRewind' : 'rewind'),
            armed ? checkIcon({ size: 14 }) : arrowBackUpIcon({ size: 14 }),
            () => {
              if (!armed) {
                confirmingRewind = index;
                return;
              }
              confirmingRewind = undefined;
              draft = markdownToDraft(message.content);
              attrs.onRewind(index);
            },
            pending,
          )
        : undefined,
      isQuestion
        ? iconButton(
            t('chat', 'editQuestion'),
            pencilIcon({ size: 14 }),
            () => {
              draft = markdownToDraft(message.content);
              attrs.onFork(index);
            },
            pending,
          )
        : undefined,
      !isQuestion && attrs.onRemember !== undefined
        ? iconButton(
            attrs.lessonsEnabled === true
              ? t('agentLessons', 'rememberThis')
              : t('agentLessons', 'rememberOff'),
            tablerBulbIcon({ size: 14 }),
            () => {
              rememberingIndex = rememberingIndex === index ? undefined : index;
            },
            attrs.lessonsEnabled !== true,
          )
        : undefined,
      iconButton(t('chat', 'copy'), tablerCopyIcon({ size: 14 }), () => copyText(message.content)),
    ]);
  };

  const lastIsPersons = (entry: ChatTabEntry): boolean =>
    entry.messages[entry.messages.length - 1]?.role === 'user';

  /** The commands the chat offers in its "/" menu, each enabled only when it can run now. */
  const chatCommands = (attrs: ChatTabAttrs): MenuEntry[] => {
    const pending = attrs.entry.pendingRequestId !== undefined;
    const { selected, selectedFiles } = attrs.folderSelection;
    const fileAttached = attrs.entry.attachments.some((attachment) => attachment.kind === 'file');
    const commands: { readonly entry: MenuEntry; readonly enabled: boolean }[] = [
      { entry: { kind: 'command', name: 'new', label: t('chat', 'newChat') }, enabled: !pending },
      {
        entry: { kind: 'command', name: 'folder', label: t('chat', 'attachFolder') },
        enabled: !pending && attrs.folderAvailable,
      },
      {
        entry: { kind: 'command', name: 'selection', label: t('chat', 'attachSelection') },
        enabled: !pending && selected > 0,
      },
      {
        entry: { kind: 'command', name: 'file', label: t('chat', 'attachFileContents') },
        enabled: !pending && selectedFiles === 1 && !fileAttached,
      },
      {
        entry: { kind: 'command', name: 'auto', label: t('chat', 'autoApproveHint') },
        enabled: !pending && attrs.folderAvailable,
      },
      {
        entry: { kind: 'command', name: 'settings', label: t('chat', 'openSettings') },
        enabled: attrs.onOpenSettings !== undefined,
      },
    ];
    return commands.filter((command) => command.enabled).map((command) => command.entry);
  };

  /** The menu as it stands: the trigger the caret is in, and what it offers; `undefined` when closed. */
  const menuState = (
    attrs: ChatTabAttrs,
  ): { readonly trigger: MenuTrigger; readonly entries: MenuEntry[] } | undefined => {
    if (slashDismissed) return undefined;
    const trigger = triggerAt(draft, composerCaret);
    if (trigger === undefined) return undefined;
    const entries: MenuEntry[] = [
      ...chatCommands(attrs),
      ...(attrs.entry.skills ?? []).map(
        (skill): MenuEntry => ({ kind: 'skill', name: skill.name, label: skill.description }),
      ),
      ...(attrs.entry.files ?? []).map(
        (path): MenuEntry => ({ kind: 'file', name: path, label: '' }),
      ),
    ];
    return { trigger, entries: matchingEntries(trigger, entries) };
  };

  /** Runs a command, or puts the chosen file or skill into the draft in place of what was typed. */
  const chooseEntry = (entry: MenuEntry, trigger: MenuTrigger, attrs: ChatTabAttrs): void => {
    slashIndex = 0;
    slashDismissed = false;
    if (entry.kind !== 'command') {
      const next = applyEntry(draft, composerCaret, trigger, entry);
      draft = next.text;
      caretAfterRedraw = next.caret;
      composerCaret = next.caret;
      return;
    }
    draft = '';
    switch (entry.name) {
      case 'new':
        attrs.onNew();
        return;
      case 'folder':
        draft = attrs.onAttachFolder()?.text ?? '';
        break;
      case 'selection':
        draft = attrs.onAttachSelection()?.text ?? '';
        break;
      case 'file':
        attrs.onAttachFileContents();
        break;
      case 'auto':
        attrs.onToggleAutoApprove();
        break;
      case 'settings':
        attrs.onOpenSettings?.();
        break;
    }
    caretAfterRedraw = draft.length;
    composerCaret = draft.length;
  };

  /** The "/" and "@" menu above the composer. */
  const menuView = (attrs: ChatTabAttrs) => {
    const menu = menuState(attrs);
    if (menu === undefined) return undefined;
    return composerMenu(
      menu.entries,
      slashIndex,
      (entry) => chooseEntry(entry, menu.trigger, attrs),
      t('chat', 'slashMenu'),
    );
  };

  /** The person's earlier messages in this conversation, newest first, without repeats in a row. */
  const sentMessages = (entry: ChatTabEntry): string[] =>
    entry.messages
      .filter((message) => message.role === 'user')
      .map((message) => message.content)
      .reverse()
      .filter((text, index, all) => text.trim() !== '' && text !== all[index - 1]);

  /**
   * ArrowUp on the first line steps back through earlier messages and ArrowDown on the last line
   * forward again, ending on what was typed before; so a question can be sent once more, say to
   * another model. Returns whether the key was used.
   */
  const recallMessage = (event: KeyboardEvent, attrs: ChatTabAttrs): boolean => {
    if (event.shiftKey || event.altKey || event.ctrlKey || event.metaKey || event.isComposing)
      return false;
    const field = event.currentTarget as HTMLTextAreaElement;
    if (field.selectionStart !== field.selectionEnd) return false;
    const caret = field.selectionStart ?? 0;
    const history = sentMessages(attrs.entry);
    let next: number | undefined;
    if (event.key === 'ArrowUp') {
      if (draft.slice(0, caret).includes('\n')) return false;
      next = recalled === undefined ? 0 : recalled + 1;
      if (next >= history.length) return false;
      if (recalled === undefined) draftBeforeRecall = draft;
    } else if (event.key === 'ArrowDown') {
      if (recalled === undefined || draft.slice(caret).includes('\n')) return false;
      next = recalled === 0 ? undefined : recalled - 1;
    } else {
      return false;
    }
    event.preventDefault();
    recalled = next;
    const text = next === undefined ? draftBeforeRecall : (history[next] ?? '');
    pastes = [];
    // The caret goes to the start going back, so the next ArrowUp keeps stepping; to the end coming
    // forward, so the next ArrowDown does.
    applyDraftEdit({ text, caret: event.key === 'ArrowUp' ? 0 : text.length });
    return true;
  };

  /**
   * The tool calls of a reply, folded into one line ("Ran 9 tool calls") that opens to the list,
   * where identical calls in a row count once, like Claude Code's.
   */
  const stepsView = (steps: readonly string[] | undefined): m.Children => {
    if (steps === undefined || steps.length === 0) return undefined;
    return m('details.fm-chat-steps', { 'aria-label': t('chat', 'steps') }, [
      m(
        'summary',
        steps.length === 1
          ? t('chat', 'stepsOne')
          : t('chat', 'stepsMany', { count: String(steps.length) }),
      ),
      m(
        'ul.fm-chat-step-list',
        groupSteps(steps).map((step) =>
          m('li.fm-chat-step', step.count > 1 ? `${step.text} ×${step.count}` : step.text),
        ),
      ),
    ]);
  };

  const submit = (attrs: ChatTabAttrs): void => {
    if (!canSendMessage(attrs.entry, draft) && !canQueueMessage(attrs.entry, draft)) return;
    recalled = undefined;
    const { skill, text } = parseSkillInvocation(
      draftToMarkdown(expandPastes(draft, pastes)),
      (attrs.entry.skills ?? []).map((item) => item.name),
    );
    // A skill needs a question to answer.
    if (skill !== undefined && text.trim() === '') return;
    followReply = true;
    attrs.onSend(text, skill);
    draft = '';
    pastes = [];
  };

  /** Applies a list edit to the draft and puts the caret where the edit leaves it. */
  const applyDraftEdit = (edit: DraftEdit): void => {
    draft = edit.text;
    caretAfterRedraw = edit.caret;
  };

  /** Grows the field with its text, one line at first, up to a limit; then it scrolls. */
  const fitHeight = (field: HTMLTextAreaElement): void => {
    field.style.height = 'auto';
    field.style.height = `${Math.min(field.scrollHeight, MAX_INPUT_HEIGHT)}px`;
  };

  /** Inserts text where the caret is, replacing any selected text in the draft. */
  const insertAtCaret = (text: string): void => {
    const start = textarea?.selectionStart ?? draft.length;
    const end = textarea?.selectionEnd ?? start;
    draft = draft.slice(0, start) + text + draft.slice(end);
    caretAfterRedraw = start + text.length;
    textarea?.focus();
  };

  /** A chrome-density flat button (DESIGN.md "button-chrome": 20px, flat). */
  const chromeButton = (
    label: string,
    onclick: () => void,
    options: {
      readonly type?: 'button' | 'submit';
      readonly disabled?: boolean;
      readonly pressed?: boolean;
    } = {},
  ) =>
    m(
      'button.btn-flat.fm-chat-chrome',
      {
        type: options.type ?? 'button',
        disabled: options.disabled ?? false,
        'aria-pressed': options.pressed === undefined ? undefined : String(options.pressed),
        onclick,
      },
      label,
    );

  /** An icon-only chrome button; the tooltip gives its name, as DESIGN.md requires. */
  const iconButton = (label: string, icon: m.Children, onclick: () => void, disabled = false) =>
    tooltip(
      label,
      m(
        'button.btn-flat.fm-chat-chrome.fm-chat-chrome-icon',
        { type: 'button', 'aria-label': label, disabled, onclick },
        icon,
      ),
    );

  /** An icon-only switch: `aria-pressed` carries its state, the tooltip names what it switches. */
  const toggleIcon = (
    label: string,
    icon: m.Children,
    pressed: boolean,
    onclick: () => void,
    disabled = false,
  ) =>
    tooltip(
      label,
      m(
        'button.btn-flat.fm-chat-chrome.fm-chat-chrome-icon',
        { type: 'button', 'aria-label': label, 'aria-pressed': String(pressed), disabled, onclick },
        icon,
      ),
    );

  const renameForm = (attrs: ChatTabAttrs, current: { id: string; title: string }) =>
    m(
      'form.fm-chat-rename',
      {
        onsubmit: (event: Event) => {
          event.preventDefault();
          attrs.onRename(current.id, current.title);
          renaming = undefined;
        },
      },
      [
        m('input.fm-chat-rename-input', {
          'aria-label': t('chat', 'rename'),
          value: current.title,
          oninput: (event: Event) => {
            current.title = (event.target as HTMLInputElement).value;
          },
        }),
        chromeButton(t('chat', 'save'), () => undefined, { type: 'submit' }),
        chromeButton(t('chat', 'cancel'), () => {
          renaming = undefined;
        }),
      ],
    );

  /** Rename and delete appear only on the open conversation, so each row stays one line. */
  const rowActions = (attrs: ChatTabAttrs, summary: ChatConversationSummary) =>
    m('.fm-chat-conversation-actions', [
      iconButton(t('chat', 'rename'), pencilIcon({ size: 14 }), () => {
        renaming = { id: summary.id, title: summary.title };
      }),
      confirmingDelete === summary.id
        ? iconButton(t('chat', 'confirmDelete'), checkIcon({ size: 14 }), () => {
            confirmingDelete = undefined;
            attrs.onDelete(summary.id);
          })
        : iconButton(t('chat', 'delete'), trashIcon({ size: 14 }), () => {
            confirmingDelete = summary.id;
          }),
    ]);

  const conversationItem = (attrs: ChatTabAttrs, summary: ChatConversationSummary) => {
    if (renaming?.id === summary.id)
      return m('li.fm-chat-conversation', renameForm(attrs, renaming));
    const selected = summary.id === attrs.entry.conversationId;
    return m(
      'li.fm-chat-conversation',
      { class: selected ? 'fm-chat-conversation-selected' : undefined },
      [
        m(
          'button.fm-chat-conversation-open',
          {
            type: 'button',
            'aria-current': selected ? 'true' : undefined,
            onclick: () => attrs.onSelect(summary.id),
          },
          summary.title === '' ? t('chat', 'untitled') : summary.title,
        ),
        selected ? rowActions(attrs, summary) : undefined,
      ],
    );
  };

  /**
   * How long the model may think; unset follows the chat role's default (task 0361). Sits after the
   * model name in the status bar with no label: the delayed tooltip names the current effort and a
   * click moves to the next one, wrapping back to the role's default.
   */
  const thinkingToggle = (attrs: ChatTabAttrs, pending: boolean) => {
    const efforts = THINKING_EFFORTS.filter((effort) => effort !== 'auto');
    const current = attrs.entry.thinking === 'auto' ? undefined : attrs.entry.thinking;
    const label =
      current === undefined
        ? t('chat', 'thinkingDefault')
        : `${t('chat', 'thinkingEffort')}: ${thinkingLabel(current)}`;
    // Default, then each effort in turn, then back to the role's default.
    const next = (): ThinkingEffort | undefined =>
      current === undefined ? efforts[0] : efforts[efforts.indexOf(current) + 1];
    return tooltip(
      label,
      m(
        'button.btn-flat.fm-chat-chrome.fm-chat-chrome-icon.fm-chat-thinking-toggle',
        {
          type: 'button',
          'aria-label': label,
          'aria-pressed': current === undefined ? 'false' : 'true',
          disabled: pending,
          onclick: () => attrs.onThinking(next()),
        },
        brainIcon({ size: 14 }),
      ),
    );
  };

  const MODE_HINTS = {
    plan: 'modePlanHint',
    ask: 'modeAskHint',
    acceptEdits: 'modeAcceptEditsHint',
    auto: 'modeAutoHint',
  } as const;

  /**
   * What the assistant may do without asking in the folder it reads (task 0391), as a button in the
   * status bar that names the mode in use and opens a list of the modes with what each allows. A
   * chat without a choice of its own follows the settings' default, so choosing that mode goes back
   * to following it. Only shown while the chat reads a folder, where it may change files.
   */
  const permissionButton = (attrs: ChatTabAttrs, pending: boolean) => {
    if (!attrs.folderAvailable) return undefined;
    const current = attrs.entry.permissionMode ?? attrs.defaultPermissionMode;
    const close = (): void => {
      modeMenuOpen = false;
    };
    return m('.fm-chat-mode', [
      tooltip(
        t('agentPermissions', 'title'),
        m(
          'button.btn-flat.fm-chat-chrome.fm-chat-mode-button',
          {
            type: 'button',
            disabled: pending,
            'aria-haspopup': 'menu',
            'aria-expanded': String(modeMenuOpen),
            'aria-label': `${t('agentPermissions', 'title')}: ${permissionModeLabel(current)}`,
            onclick: () => {
              const opening = !modeMenuOpen;
              if (opening) closeAllMenus();
              modeMenuOpen = opening;
            },
          },
          permissionModeLabel(current),
        ),
      ),
      modeMenuOpen
        ? [
            m('.fm-view-mode-menu-backdrop', { onclick: close }),
            m(
              '.fm-view-mode-menu.fm-chat-mode-menu',
              { role: 'menu', 'aria-label': t('agentPermissions', 'title') },
              AGENT_PERMISSION_MODES.map((mode) =>
                m(
                  'button.fm-view-mode-menu-item.fm-chat-mode-item',
                  {
                    key: mode,
                    type: 'button',
                    role: 'menuitemradio',
                    'aria-checked': String(mode === current),
                    onclick: () => {
                      close();
                      attrs.onPermissionMode(
                        mode === attrs.defaultPermissionMode ? undefined : mode,
                      );
                    },
                  },
                  [
                    m('span.fm-chat-mode-name', permissionModeLabel(mode)),
                    m('span.fm-chat-mode-hint', t('agentPermissions', MODE_HINTS[mode])),
                    mode === current
                      ? m(
                          'span.fm-chat-mode-check',
                          { 'aria-hidden': 'true' },
                          checkIcon({ size: 14 }),
                        )
                      : undefined,
                  ],
                ),
              ),
            ),
          ]
        : undefined,
    ]);
  };

  const currentTitle = (entry: ChatTabEntry): string | undefined => {
    const summary = entry.conversations.find((item) => item.id === entry.conversationId);
    if (summary === undefined) return undefined;
    return summary.title === '' ? t('chat', 'untitled') : summary.title;
  };

  /**
   * The attach commands sit in the status bar and follow the other pane: the listing needs a
   * folder; the selection needs at least one entry; the file contents need exactly one file that is
   * small enough, and only once per message.
   */
  const attachCommands = (attrs: ChatTabAttrs) => {
    const pending = attrs.entry.pendingRequestId !== undefined;
    const { selected, selectedFiles } = attrs.folderSelection;
    const fileAttached = attrs.entry.attachments.some((attachment) => attachment.kind === 'file');
    // Icon-only, like the pane's own status bar; each tooltip gives the command's name.
    return [
      iconButton(
        t('chat', 'attachFolder'),
        folderOpenIcon({ size: 14 }),
        () => {
          const attachment = attrs.onAttachFolder();
          if (attachment !== undefined) insertAtCaret(attachment.text);
        },
        pending || !attrs.folderAvailable,
      ),
      iconButton(
        t('chat', 'attachSelection'),
        listIcon({ size: 14 }),
        () => {
          const attachment = attrs.onAttachSelection();
          if (attachment !== undefined) insertAtCaret(attachment.text);
        },
        pending || selected === 0,
      ),
      iconButton(
        t('chat', 'attachFileContents'),
        fileTextIcon({ size: 14 }),
        () => attrs.onAttachFileContents(),
        pending || selectedFiles !== 1 || fileAttached,
      ),
      // Like the terminal's Auto: changes to files go ahead without asking. It matters only while
      // the assistant reads the other pane's folder, which is also where it may change files.
      attrs.folderAvailable
        ? toggleIcon(
            t('chat', 'autoApproveHint'),
            boltIcon({ size: 14 }),
            attrs.entry.autoApprove === true,
            () => attrs.onToggleAutoApprove(),
            pending,
          )
        : undefined,
    ];
  };

  return {
    onremove: () => {
      unregisterMenus();
    },
    view: ({ attrs }) => {
      const { entry } = attrs;
      const pending = entry.pendingRequestId !== undefined;
      const current = currentTitle(entry);
      const modelName = chatModelName();
      // A queued message that will not be sent comes back into the field.
      if (entry.restoredDraft !== undefined) {
        applyDraftEdit({ text: entry.restoredDraft, caret: entry.restoredDraft.length });
        entry.restoredDraft = undefined;
      }
      return m('section.fm-chat', [
        m('header.fm-chat-header', [
          m('span.fm-chat-title', t('chat', 'title')),
          m('span.fm-chat-separator', { 'aria-hidden': 'true' }, chevronRightIcon({ size: 12 })),
          // Chat › <title>: the title opens the list of earlier conversations.
          tooltip(
            t('chat', 'conversations'),
            m(
              'button.btn-flat.fm-chat-chrome.fm-chat-toggle',
              {
                type: 'button',
                'aria-expanded': String(listOpen),
                'aria-controls': listOpen ? 'fm-chat-list' : undefined,
                'aria-label': `${t('chat', 'conversations')}: ${current ?? t('chat', 'untitled')}`,
                onclick: () => {
                  listOpen = !listOpen;
                },
              },
              [m('span.fm-chat-current', current ?? t('chat', 'untitled'))],
            ),
            { class: 'fm-chat-toggle-wrap' },
          ),
          // The pane's trailing actions, in the same order as the image pane's: a new chat, the AI
          // settings, a new tab. The favourites menu the file panes carry means nothing here.
          iconButton(
            t('chat', 'newChat'),
            messageCircleIcon({ size: 16 }),
            () => attrs.onNew(),
            pending,
          ),
          // The settings sit second, as in the image pane; the favourites menu does not apply here.
          attrs.onOpenSettings === undefined
            ? undefined
            : iconButton(t('chat', 'openSettings'), settingsIcon({ size: 16 }), () =>
                attrs.onOpenSettings?.(),
              ),
          attrs.onNewTab === undefined
            ? undefined
            : iconButton(t('pane', 'newTab'), plusIcon({ size: 16 }), () => attrs.onNewTab?.()),
        ]),
        m('.fm-chat-body', [
          listOpen
            ? m(
                'section.fm-chat-list',
                {
                  id: 'fm-chat-list',
                  role: 'navigation',
                  'aria-label': t('chat', 'conversations'),
                },
                m(
                  'ul',
                  entry.conversations.map((summary) => conversationItem(attrs, summary)),
                ),
              )
            : undefined,
          m('.fm-chat-main', [
            m(
              '.fm-chat-messages',
              {
                role: 'log',
                'aria-live': 'polite',
                oncreate: ({ dom }: VnodeDOM) => {
                  dom.scrollTop = dom.scrollHeight;
                },
                // Reading back up stops the follow; reaching the bottom resumes it.
                // An event handler gets the event, not the vnode: `dom` is only on lifecycle hooks.
                // No redraw: scrolling changes no view state, only whether the next redraw follows.
                onscroll: (event: Event & { redraw?: boolean }) => {
                  event.redraw = false;
                  const box = event.currentTarget as HTMLElement;
                  followReply = box.scrollHeight - box.scrollTop - box.clientHeight < 48;
                },
                // New text streams in after the last render: keep the end in view while following.
                onupdate: ({ dom }: VnodeDOM) => {
                  if (followReply) dom.scrollTop = dom.scrollHeight;
                },
              },
              entry.messages.map((message, index) =>
                m(`.fm-chat-message.fm-chat-message-${message.role}`, [
                  stepsView(message.steps),
                  message.role === 'assistant'
                    ? reply(message.content)
                    : m('.fm-chat-text', markdownToDraft(message.content)),
                  message.context
                    ? m('details.fm-chat-context', [
                        m('summary', t('chat', 'attachedContext')),
                        m('pre.fm-chat-preview', message.context),
                      ])
                    : undefined,
                  messageActions(attrs, message, index),
                  rememberingIndex === index && attrs.onRemember !== undefined
                    ? m(RememberLessonForm, {
                        onSubmit: (words: string, tool?: string) =>
                          attrs.onRemember?.(words, tool) ?? Promise.resolve(),
                        onClose: () => {
                          rememberingIndex = undefined;
                          m.redraw();
                        },
                      })
                    : undefined,
                ]),
              ),
              stepsView(entry.steps),
              // What the reply changed, and what it waits to change (task 0371).
              entry.changes?.map((change) =>
                m('details.fm-chat-change', [
                  m('summary', [
                    t('chat', 'changedFile', { path: change.path }),
                    ' ',
                    m('span.fm-diff-added', `+${change.added}`),
                    ' ',
                    m('span.fm-diff-removed', `−${change.removed}`),
                  ]),
                  diffView(change.diff),
                ]),
              ),
              entry.approvals?.map((approval) =>
                fileApprovalCard(approval, (decision) => attrs.onApprove(approval.id, decision)),
              ),
              // The choices of a question the model asked; one click answers it.
              !pending && entry.questionOptions !== undefined && entry.questionOptions.length > 0
                ? m(
                    '.fm-chat-question-options',
                    { role: 'group', 'aria-label': t('chat', 'questionOptions') },
                    entry.questionOptions.map((option) =>
                      m(
                        'button.btn-flat.fm-chat-chrome.fm-chat-question-option',
                        {
                          type: 'button',
                          onclick: () => {
                            entry.questionOptions = undefined;
                            attrs.onSend(option);
                          },
                        },
                        option,
                      ),
                    ),
                  )
                : undefined,
              entry.streamedText
                ? m('.fm-chat-message.fm-chat-message-assistant.fm-chat-streaming', [
                    reply(entry.streamedText),
                  ])
                : undefined,
              // A reply cut short by a failure stays visible, so nothing that streamed is lost.
              !pending && entry.partialReply
                ? m('.fm-chat-message.fm-chat-message-assistant.fm-chat-partial', [
                    reply(entry.partialReply),
                  ])
                : undefined,
              pending && entry.progress !== undefined
                ? m('p.fm-chat-pending', { role: 'status' }, entry.progress)
                : pending && !entry.streamedText
                  ? m('p.fm-chat-pending', t('chat', 'waitingForModel'))
                  : undefined,
            ),
            entry.error
              ? m('.fm-chat-error', { role: 'alert' }, [
                  m('span', entry.error),
                  !pending && lastIsPersons(entry)
                    ? m(
                        'button.btn-flat.fm-chat-chrome.fm-chat-retry',
                        {
                          type: 'button',
                          disabled: !!entry.pendingImagePastes,
                          onclick: () => attrs.onRetry(),
                        },
                        [refreshIcon({ size: 14 }), m('span', t('chat', 'retry'))],
                      )
                    : undefined,
                  failureNeedsSettings(entry.failure) && attrs.onOpenSettings
                    ? m(
                        'button.btn-flat.fm-chat-chrome',
                        {
                          type: 'button',
                          onclick: () => attrs.onOpenSettings?.(),
                        },
                        t('chat', 'openSettings'),
                      )
                    : undefined,
                ])
              : undefined,
            // One box holds the attached pills above the text field, so the context travels with the
            // question it belongs to.
            m(
              'form.fm-chat-composer',
              {
                onsubmit: (event: Event) => {
                  event.preventDefault();
                  submit(attrs);
                },
              },
              [
                menuView(attrs),
                entry.attachments.length === 0 && attrs.images.length === 0
                  ? undefined
                  : m('.fm-chat-pills', { role: 'list', 'aria-label': t('chat', 'willSend') }, [
                      ...attrs.images.map((image) =>
                        m('.fm-chat-pill.fm-chat-pill-image', { role: 'listitem' }, [
                          // The thumbnail opens the full image in MaterialBox.
                          m(MaterialBox, {
                            src: image.previewUrl,
                            alt: t('chat', 'imageAlt'),
                            width: 20,
                            height: 20,
                          }),
                          m('span.fm-chat-pill-label', t('chat', 'imageLabel')),
                          iconButton(
                            t('chat', 'remove'),
                            closeIcon({ size: 12 }),
                            () => attrs.onRemoveImage(image.id),
                            pending,
                          ),
                        ]),
                      ),
                      attrs.images.length === 0
                        ? undefined
                        : m(
                            '.fm-chat-pill-label',
                            { role: 'listitem' },
                            `${attrs.images.length}/${CHAT_IMAGE_MAX_COUNT}`,
                          ),
                      ...entry.attachments.map((attachment) =>
                        m('.fm-chat-pill', { role: 'listitem' }, [
                          m('span.fm-chat-pill-label', attachment.label),
                          iconButton(
                            t('chat', 'remove'),
                            closeIcon({ size: 12 }),
                            () => attrs.onDetach(attachment.id),
                            pending,
                          ),
                        ]),
                      ),
                    ]),
                m('.fm-chat-composer-row', [
                  m('textarea.fm-chat-input', {
                    'aria-label': t('chat', 'placeholder'),
                    placeholder: t('chat', 'placeholder'),
                    value: draft,
                    // Typing stays possible while a reply is written (the question may be answered
                    // next); only sending waits for the reply to end.
                    disabled: entry.conversationId === undefined,
                    rows: 1,
                    oncreate: ({ dom }: VnodeDOM) => {
                      textarea = dom as HTMLTextAreaElement;
                      fitHeight(textarea);
                    },
                    onupdate: ({ dom }: VnodeDOM) => {
                      fitHeight(dom as HTMLTextAreaElement);
                      if (caretAfterRedraw === undefined) return;
                      const caret = caretAfterRedraw;
                      caretAfterRedraw = undefined;
                      composerCaret = caret;
                      (dom as HTMLTextAreaElement).setSelectionRange(caret, caret);
                    },
                    onfocus: () => attrs.onPrepareImagePaste(),
                    oninput: (event: Event) => {
                      const field = event.target as HTMLTextAreaElement;
                      draft = field.value;
                      recalled = undefined;
                      composerCaret = field.selectionStart ?? draft.length;
                      // A dash typed at the start of a line becomes a bullet, in place.
                      const bullet = convertTypedBullet(
                        draft,
                        field.selectionStart ?? draft.length,
                      );
                      if (bullet !== undefined) applyDraftEdit(bullet);
                      // Typing "/" or "@" opens the menu, and loads what it offers.
                      slashIndex = 0;
                      slashDismissed = false;
                      if (triggerAt(draft, field.selectionStart ?? draft.length) !== undefined) {
                        attrs.onLoadMenu?.();
                      }
                    },
                    onkeydown: (event: KeyboardEvent) => {
                      composerCaret =
                        (event.currentTarget as HTMLTextAreaElement).selectionStart ?? draft.length;
                      const menu = menuState(attrs);
                      if (menu !== undefined && menu.entries.length > 0) {
                        const current = Math.min(slashIndex, menu.entries.length - 1);
                        if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
                          event.preventDefault();
                          slashIndex = movedIndex(
                            current,
                            menu.entries.length,
                            event.key === 'ArrowDown' ? 1 : -1,
                          );
                          return;
                        }
                        if (event.key === 'Escape') {
                          event.preventDefault();
                          slashDismissed = true;
                          return;
                        }
                        // A command typed in full is sent by Enter, not chosen again.
                        const entry = menu.entries[current];
                        const sends =
                          event.key === 'Enter' &&
                          (event.shiftKey ||
                            event.isComposing ||
                            (entry !== undefined && typedInFull(menu.trigger, entry)));
                        if ((event.key === 'Tab' || event.key === 'Enter') && !sends) {
                          event.preventDefault();
                          if (entry !== undefined) chooseEntry(entry, menu.trigger, attrs);
                          return;
                        }
                      }
                      if (event.key === 'Escape' && attrs.entry.queued !== undefined) {
                        event.preventDefault();
                        attrs.onTakeBackQueued?.();
                        return;
                      }
                      if (recallMessage(event, attrs)) return;
                      if (handleTextareaLineKey(event, event.currentTarget as HTMLTextAreaElement))
                        return;
                      if (event.key === 'Enter' && !event.shiftKey && !event.isComposing) {
                        const field = event.currentTarget as HTMLTextAreaElement;
                        // Enter on a list item starts the next item; on an empty one, it ends the list.
                        const next = continueList(field.value, field.selectionStart ?? 0);
                        if (next !== undefined) {
                          event.preventDefault();
                          applyDraftEdit(next);
                          return;
                        }
                        event.preventDefault();
                        submit(attrs);
                      }
                    },
                    // Short pastes go in as typed. A long one shows a placeholder; its text is sent
                    // in place of the placeholder. Pasted images and other data keep the default.
                    onpaste: (event: ClipboardEvent) => {
                      // Pasted images go to the next message, when the chat endpoint accepts them.
                      const images = pastedImageFiles(event.clipboardData?.items ?? []);
                      if (images.length > 0) {
                        // Leave native paste available, including for mixed text/image clipboards.
                        attrs.onPasteImages(images);
                        return;
                      }
                      const text = event.clipboardData?.getData('text/plain') ?? '';
                      if (text.trim() === '' || !isLongPaste(text)) return;
                      event.preventDefault();
                      pasteCount += 1;
                      const placeholder = pastePlaceholder(text, pasteCount);
                      pastes = [...pastes, { placeholder, text }];
                      insertAtCaret(placeholder);
                    },
                  }),
                  // Trailing controls: the send key is the Enter glyph; a microphone joins here later.
                  m('.fm-chat-composer-actions', [
                    entry.queued === undefined
                      ? undefined
                      : m('span.fm-chat-queued-hint', t('terminal', 'composerQueued')),
                    pending
                      ? tooltip(
                          t('chat', 'stop'),
                          m(
                            'button.btn-flat.fm-chat-chrome.fm-chat-chrome-icon.fm-chat-stop',
                            {
                              type: 'button',
                              'aria-label': t('chat', 'stop'),
                              onclick: () => attrs.onStop(),
                            },
                            playerStopIcon({ size: 14 }),
                          ),
                        )
                      : tooltip(
                          t('chat', 'send'),
                          m(
                            'button.btn-flat.fm-chat-chrome.fm-chat-chrome-icon.fm-chat-send',
                            {
                              type: 'submit',
                              'aria-label': t('chat', 'send'),
                              disabled: !canSendMessage(entry, draft),
                            },
                            cornerDownLeftIcon({ size: 14 }),
                          ),
                        ),
                  ]),
                ]),
              ],
            ),
          ]),
        ]),
        m('footer.fm-chat-status', [
          attrs.followedFolder === undefined
            ? undefined
            : m('span.fm-chat-folder', { title: attrs.followedFolder }, attrs.followedFolder),
          modelName === undefined
            ? undefined
            : m('span.fm-chat-model', { title: t('chat', 'modelTitle') }, modelName),
          thinkingToggle(attrs, entry.pendingRequestId !== undefined),
          ...attachCommands(attrs),
          permissionButton(attrs, entry.pendingRequestId !== undefined),
        ]),
      ]);
    },
  };
};
