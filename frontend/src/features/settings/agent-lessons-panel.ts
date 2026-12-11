import m, { type FactoryComponent } from 'mithril';
import { FlatButton, Switch } from 'mithril-materialized';
import type { FileManagerClient } from '../../api/client/file-manager-client';
import { errorText, t } from '../../i18n';
import type { AgentLesson, AgentLessonStatus, AgentLessons } from '../../models';

export type AgentLessonsClient = Pick<
  FileManagerClient,
  'listAgentLessons' | 'setAgentLessonStatus' | 'deleteAgentLesson'
>;

export interface AgentLessonsPanelAttrs {
  readonly client: AgentLessonsClient;
  /** The draft's `agentLessons` and `agentLessonsAutoActivate` settings. */
  readonly learn: boolean;
  readonly autoActivate: boolean;
  readonly onLearnChange: (learn: boolean) => void;
  readonly onAutoActivateChange: (autoActivate: boolean) => void;
  /** Opens a lesson's note for editing; absent when the host cannot open notes. */
  readonly onEdit?: ((path: string) => void) | undefined;
}

/** The success rate shown for a lesson: `—` until it has been used. */
export function successRateText(lesson: Pick<AgentLesson, 'uses' | 'successes'>): string {
  if (lesson.uses <= 0) return '—';
  return `${Math.round((lesson.successes / lesson.uses) * 100)}% (${lesson.successes}/${lesson.uses})`;
}

/** The status changes a lesson in `status` offers, as target statuses. */
export function lessonStatusActions(status: AgentLessonStatus): readonly AgentLessonStatus[] {
  switch (status) {
    case 'proposed':
      return ['active', 'retired'];
    case 'active':
      return ['retired'];
    case 'retired':
      return ['active'];
  }
}

function statusLabel(status: AgentLessonStatus): string {
  switch (status) {
    case 'proposed':
      return t('agentLessons', 'statusProposed');
    case 'active':
      return t('agentLessons', 'statusActive');
    case 'retired':
      return t('agentLessons', 'statusRetired');
  }
}

function sourceLabel(source: AgentLesson['source']): string {
  return source === 'person'
    ? t('agentLessons', 'sourcePerson')
    : t('agentLessons', 'sourceRecovery');
}

function isAbort(error: unknown): boolean {
  return error instanceof DOMException && error.name === 'AbortError';
}

/**
 * Settings → Assistant → lessons (task 0410): the two switches and the list of lessons the
 * assistants learned, with activate, retire, edit (opens the note) and delete. The list is fetched
 * on open and after each action; it is not shared state, like the other settings sub-panels.
 */
export const AgentLessonsPanel: FactoryComponent<AgentLessonsPanelAttrs> = () => {
  let loaded: AgentLessons | undefined;
  let error: string | undefined;
  let confirmingId: string | undefined;
  let busy = false;
  let controller = new AbortController();

  async function refresh(client: AgentLessonsClient): Promise<void> {
    try {
      loaded = await client.listAgentLessons(controller.signal);
    } catch (failure) {
      if (isAbort(failure)) return;
      error = errorText(failure);
    }
    m.redraw();
  }

  async function act(client: AgentLessonsClient, run: () => Promise<unknown>): Promise<void> {
    busy = true;
    error = undefined;
    try {
      await run();
    } catch (failure) {
      if (isAbort(failure)) return;
      error = errorText(failure);
    }
    confirmingId = undefined;
    busy = false;
    await refresh(client);
  }

  const row = (attrs: AgentLessonsPanelAttrs, lesson: AgentLesson): m.Children =>
    m('.fm-lesson', { key: lesson.id, 'data-status': lesson.status }, [
      m('.fm-lesson-text', [
        m('strong.fm-lesson-when', lesson.when),
        m('span.fm-lesson-arrow', ' → '),
        m('span.fm-lesson-do', lesson.do),
      ]),
      m('.fm-lesson-meta.helper-text', [
        lesson.tool ? m('span.fm-lesson-tool', lesson.tool) : undefined,
        m('span.fm-lesson-status', statusLabel(lesson.status)),
        m('span.fm-lesson-source', sourceLabel(lesson.source)),
        m('span.fm-lesson-uses', t('agentLessons', 'uses', { count: lesson.uses })),
        m('span.fm-lesson-rate', `${t('agentLessons', 'successRate')}: ${successRateText(lesson)}`),
      ]),
      m('.fm-lesson-actions', [
        lessonStatusActions(lesson.status).map((target) =>
          m(FlatButton, {
            key: target,
            className: `fm-lesson-${target === 'active' ? 'activate' : 'retire'}`,
            label: t('agentLessons', target === 'active' ? 'activate' : 'retire'),
            disabled: busy,
            onclick: () =>
              void act(attrs.client, () =>
                attrs.client.setAgentLessonStatus(lesson.id, target, controller.signal),
              ),
          }),
        ),
        attrs.onEdit === undefined
          ? undefined
          : m(FlatButton, {
              className: 'fm-lesson-edit',
              label: t('agentLessons', 'edit'),
              onclick: () => attrs.onEdit?.(lesson.path),
            }),
        confirmingId === lesson.id
          ? m('span.fm-lesson-confirm', { role: 'alertdialog' }, [
              m('span', t('agentLessons', 'confirmDelete')),
              m(FlatButton, {
                className: 'fm-lesson-delete-confirm',
                label: t('agentLessons', 'deleteConfirm'),
                disabled: busy,
                onclick: () =>
                  void act(attrs.client, () =>
                    attrs.client.deleteAgentLesson(lesson.id, controller.signal),
                  ),
              }),
              m(FlatButton, {
                className: 'fm-lesson-delete-cancel',
                label: t('agentLessons', 'cancel'),
                onclick: () => {
                  confirmingId = undefined;
                },
              }),
            ])
          : m(FlatButton, {
              className: 'fm-lesson-delete',
              label: t('agentLessons', 'delete'),
              disabled: busy,
              onclick: () => {
                confirmingId = lesson.id;
              },
            }),
      ]),
    ]);

  return {
    oninit: ({ attrs }) => void refresh(attrs.client),
    onremove: () => {
      controller.abort();
      controller = new AbortController();
    },
    view: ({ attrs }) =>
      m('.fm-agent-lessons', [
        m('h6', t('agentLessons', 'title')),
        m(Switch, {
          className: 'fm-agent-lessons-learn',
          label: t('agentLessons', 'learn'),
          checked: attrs.learn,
          left: t('agentLessons', 'off'),
          right: t('agentLessons', 'on'),
          onchange: (checked: boolean) => attrs.onLearnChange(checked),
        }),
        m('p.helper-text', t('agentLessons', 'learnHint')),
        loaded?.notesConfigured === false
          ? m('p.fm-lessons-no-notes', { role: 'status' }, t('agentLessons', 'noNotes'))
          : undefined,
        m(Switch, {
          className: 'fm-agent-lessons-auto',
          label: t('agentLessons', 'autoActivate'),
          checked: attrs.autoActivate,
          disabled: !attrs.learn,
          left: t('agentLessons', 'off'),
          right: t('agentLessons', 'on'),
          onchange: (checked: boolean) => attrs.onAutoActivateChange(checked),
        }),
        m('p.helper-text', t('agentLessons', 'autoActivateHint')),
        error === undefined ? undefined : m('p.fm-lessons-error', { role: 'alert' }, error),
        loaded === undefined
          ? undefined
          : loaded.lessons.length === 0
            ? m('p.fm-mcp-empty.fm-lessons-empty', t('agentLessons', 'empty'))
            : m(
                '.fm-lessons-list',
                loaded.lessons.map((lesson) => row(attrs, lesson)),
              ),
      ]),
  };
};
