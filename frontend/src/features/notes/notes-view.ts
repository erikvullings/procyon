/** The Notes tab (task 0571): the notes on the left, the chosen one on the right. */
import m, { type FactoryComponent } from 'mithril';
import { technicalTextInputAttrs } from '../../a11y/technical-text-input';
import type { NotesClient } from '../../api/client/notes-client';
import { t } from '../../i18n';
import type { Location } from '../../models';
import { calculateVisibleWindow } from '../directory-table/windowing';
import { isSafeExternalUrl } from '../editor/link-actions';
import { markdownLinkTarget } from '../editor/markdown-links';
import { safeMarkdownHtml } from '../editor/markdown-preview';
import { newTabButton } from '../panes/tab-strip';
import { BacklinksPanel } from './backlinks-panel';
import './notes-view.css';
import { isDirty, type NotesViewController, type OpenNote } from './notes-view-controller';

export interface NotesViewAttrs {
  readonly controller: NotesViewController;
  readonly client: Pick<NotesClient, 'getNoteBacklinks'>;
  readonly onNewTab?: () => void;
  readonly onSetUp: () => void;
  /** Starts the rename dialog, which updates the links to the note. */
  readonly onRename: (location: Location, path: string) => void;
  readonly onExternalLink: (url: string) => void;
  readonly notify: (message: string) => void;
}

/** Matches the row height in `notes-view.css`. */
const ROW_HEIGHT = 40;

interface Row {
  readonly location: Location;
  readonly title: string;
  readonly detail: string;
}

function rows(controller: NotesViewController): readonly Row[] {
  const { hits, notes } = controller.state;
  if (hits !== undefined)
    return hits.map((hit) => ({ location: hit.location, title: hit.title, detail: hit.path }));
  return notes.map((note) => {
    const folders = note.path.split('/');
    const name = folders.pop() ?? note.path;
    return {
      location: note.location,
      title: name.replace(/\.(md|markdown|txt)$/iu, ''),
      detail: folders.join('/'),
    };
  });
}

const NoteList: FactoryComponent<NotesViewAttrs> = () => {
  let scrollTop = 0;
  let height = 600;
  const measure = ({ dom }: m.VnodeDOM): void => {
    const measured = (dom as HTMLElement).clientHeight;
    if (measured > 0) height = measured;
  };
  return {
    view: ({ attrs }) => {
      const { controller } = attrs;
      const list = rows(controller);
      const visible = calculateVisibleWindow({
        entryCount: list.length,
        rowHeight: ROW_HEIGHT,
        scrollTop: Math.min(scrollTop, Math.max(0, list.length * ROW_HEIGHT - height)),
        viewportHeight: height,
        overscan: 5,
      });
      const selected = controller.state.selected?.location.uri;
      return m(
        '.fm-notes-list',
        {
          oncreate: measure,
          onupdate: measure,
          onscroll: (event: Event) => {
            scrollTop = (event.target as HTMLElement).scrollTop;
          },
        },
        m(
          '.fm-notes-list-space',
          { style: { height: `${visible.totalHeight}px` } },
          m(
            'ul',
            { style: { transform: `translateY(${visible.offsetTop}px)` } },
            list.slice(visible.start, visible.end).map((row) =>
              m(
                'li',
                { key: row.location.uri },
                m(
                  'button',
                  {
                    type: 'button',
                    title: row.detail,
                    'aria-current': row.location.uri === selected ? 'true' : undefined,
                    onclick: () => void controller.open(row.location),
                  },
                  [m('span', row.title), m('small', row.detail)],
                ),
              ),
            ),
          ),
        ),
      );
    },
  };
};

function follow(attrs: NotesViewAttrs, event: MouseEvent): void {
  const anchor = event.target instanceof Element ? event.target.closest('a[href]') : null;
  if (anchor === null) return;
  // The web view itself never navigates.
  event.preventDefault();
  const target = markdownLinkTarget(anchor);
  if (target === undefined) return;
  if (target.kind === 'url') {
    if (isSafeExternalUrl(target.url)) attrs.onExternalLink(target.url);
    else attrs.notify(t('editorLinks', 'unsafeUrl'));
    return;
  }
  const found =
    target.kind === 'task'
      ? undefined
      : attrs.controller.resolve(target.kind === 'wiki' ? target.name : target.path);
  if (found === undefined) attrs.notify(t('editorLinks', 'notFound'));
  else void attrs.controller.open(found);
}

function editor(attrs: NotesViewAttrs, note: OpenNote): m.Children {
  const { controller } = attrs;
  const { busy } = controller.state;
  return [
    m('.fm-notes-view-toolbar', [
      m('span.fm-notes-view-path', note.path),
      m(
        'button.fm-notes-view-button',
        { type: 'button', disabled: !isDirty(note), onclick: () => void controller.save() },
        t('notes', 'viewSave'),
      ),
    ]),
    // Its own list: the key gives each note a fresh textarea, with its own undo.
    [
      m('textarea.fm-notes-view-text', {
        key: note.location.uri,
        ...technicalTextInputAttrs,
        spellcheck: true,
        readonly: busy,
        'aria-label': note.path,
        value: note.content,
        oninput: (event: InputEvent) =>
          controller.edit((event.target as HTMLTextAreaElement).value),
        // Also covers leaving for another tab or pane.
        onblur: () => void controller.save(),
      }),
    ],
  ];
}

function detail(attrs: NotesViewAttrs): m.Children {
  const { controller } = attrs;
  const { selected, error } = controller.state;
  const problem =
    error === undefined
      ? undefined
      : m('.fm-notes-view-error', { role: 'alert' }, [
          m('span', error),
          isDirty(selected)
            ? m(
                'button.fm-notes-view-button',
                { type: 'button', onclick: () => void controller.reload() },
                t('notes', 'viewDiscard'),
              )
            : undefined,
        ]);
  if (selected === undefined) return [problem, m('p.fm-notes-view-hint', t('notes', 'viewChoose'))];
  return [
    problem,
    editor(attrs, selected),
    m('.fm-notes-view-preview', { onclick: (event: MouseEvent) => follow(attrs, event) }, [
      m.trust(safeMarkdownHtml(selected.content)),
    ]),
    m(BacklinksPanel, {
      client: attrs.client,
      location: selected.location,
      version: selected.file.revision,
      onOpen: (location) => void controller.open(location),
      onRename: (location, path) => {
        // A rename rewrites notes, so the edit has to be on disk first.
        void controller.save().then((saved) => {
          if (saved) attrs.onRename(location, path);
        });
      },
    }),
  ];
}

export const NotesView: FactoryComponent<NotesViewAttrs> = () => {
  let title = '';
  return {
    view: ({ attrs }) => {
      const { controller } = attrs;
      const { phase, query, truncated, notes } = controller.state;
      return m(
        '.fm-notes-view',
        {
          onkeydown: (event: KeyboardEvent) => {
            if (event.key.toLowerCase() === 's' && (event.ctrlKey || event.metaKey)) {
              event.preventDefault();
              void controller.save();
            }
          },
        },
        [
          m('.fm-notes-view-header', [
            m('h2', t('notes', 'viewTitle')),
            phase !== 'ready'
              ? undefined
              : [
                  m(
                    'button.fm-notes-view-button',
                    { type: 'button', onclick: () => void controller.openToday() },
                    t('notes', 'viewToday'),
                  ),
                  m(
                    'form.fm-notes-view-new',
                    {
                      onsubmit: (event: SubmitEvent) => {
                        event.preventDefault();
                        void controller.create(title);
                        title = '';
                      },
                    },
                    [
                      m('input', {
                        'aria-label': t('notes', 'viewNew'),
                        placeholder: t('notes', 'viewNew'),
                        value: title,
                        oninput: (event: InputEvent) => {
                          title = (event.target as HTMLInputElement).value;
                        },
                      }),
                    ],
                  ),
                  m(
                    'button.fm-notes-view-button',
                    { type: 'button', onclick: () => void controller.refresh() },
                    t('notes', 'viewRefresh'),
                  ),
                ],
            attrs.onNewTab === undefined ? undefined : newTabButton(attrs.onNewTab),
          ]),
          phase === 'loading'
            ? undefined
            : phase === 'setup'
              ? m('.fm-notes-view-setup', [
                  m('p', t('notes', 'viewNoFolder')),
                  m(
                    'button.fm-notes-view-button',
                    { type: 'button', onclick: attrs.onSetUp },
                    t('notes', 'viewSetUp'),
                  ),
                ])
              : m('.fm-notes-view-columns', [
                  m('.fm-notes-view-side', [
                    m('input.fm-notes-view-search', {
                      type: 'search',
                      'aria-label': t('notes', 'viewSearch'),
                      placeholder: t('notes', 'viewSearch'),
                      value: query,
                      oninput: (event: InputEvent) =>
                        void controller.search((event.target as HTMLInputElement).value),
                    }),
                    m(NoteList, attrs),
                    truncated
                      ? m(
                          'p.fm-notes-view-hint',
                          t('notes', 'viewTruncated', { count: notes.length }),
                        )
                      : undefined,
                  ]),
                  m('.fm-notes-view-detail', detail(attrs)),
                ]),
        ],
      );
    },
  };
};
