import m, { type FactoryComponent } from 'mithril';
import type { FileManagerClient } from '../../api/client/file-manager-client';
import { t } from '../../i18n';
import type { Location } from '../../models/location';
import type {
  ApprovedMove,
  FilingRule,
  OrganizerPreview,
  OrganizerRequest,
  WatchedFolder,
} from '../../models/watched-folders';

interface Attrs {
  client: FileManagerClient;
  paneFolders: { left?: Location; right?: Location };
}

function name(location: Location): string {
  const segment = location.uri.replace(/\/$/, '').split('/').at(-1) || location.uri;
  try {
    return decodeURIComponent(segment);
  } catch {
    return segment;
  }
}

export const WatchedFoldersSettings: FactoryComponent<Attrs> = () => {
  let folders: WatchedFolder[] = [];
  let root: Location | undefined;
  let paused = false;
  let hours = 48;
  let rules: FilingRule[] = [];
  let useEmbeddings = true;
  let allowCloud = false;
  let preview: OrganizerPreview | undefined;
  let assignments: ApprovedMove[] = [];
  let destinations = new Map<string, string>();
  let newDestination = '';
  let omitted = new Set<string>();
  let job: string | undefined;
  let busy = false;
  let error: string | undefined;
  let previewError: string | undefined;
  let alive = true;
  let timer: number | undefined;

  function open(location: Location): void {
    root = location;
    const saved = folders.find((folder) => folder.root.uri === location.uri);
    hours = saved?.delayHours ?? 48;
    paused = saved?.paused ?? false;
    rules = saved?.rules.map((rule) => ({ ...rule })) ?? [];
    preview = undefined;
    assignments = [];
    destinations = new Map(
      saved?.classification?.destinations.map(({ folder, description }) => [folder, description]),
    );
    useEmbeddings = saved?.classification?.useEmbeddings ?? true;
    allowCloud = saved?.classification?.allowCloud ?? false;
    newDestination = '';
    omitted = new Set();
    error = undefined;
    previewError = undefined;
  }

  async function run(client: FileManagerClient, request: OrganizerRequest): Promise<void> {
    busy = true;
    error = undefined;
    if (request.action === 'preview') {
      previewError = undefined;
      preview = undefined;
      assignments = [];
      newDestination = '';
      omitted.clear();
    }
    try {
      const response = await client.manageWatchedFolders(request);
      if (request.action !== 'preview' && request.action !== 'cancel') {
        folders = response.folders;
      }
      if (response.jobId) {
        if (!alive) {
          await client.manageWatchedFolders({ action: 'cancel', jobId: response.jobId });
        } else {
          job = response.jobId;
        }
      }
      if (request.action === 'save') {
        preview = undefined;
        assignments = [];
        omitted.clear();
      }
      if (request.action === 'remove') root = undefined;
    } catch (failure) {
      const message = failure instanceof Error ? failure.message : String(failure);
      if (request.action === 'preview') previewError = message;
      else error = message;
    } finally {
      busy = false;
      if (alive) m.redraw();
    }
  }

  function input(
    label: string,
    value: string,
    change: (value: string) => void,
    attrs: Record<string, unknown> = {},
  ) {
    return m('label', [
      label,
      m('input', {
        ...attrs,
        value,
        oninput: (event: InputEvent) => change((event.target as HTMLInputElement).value),
      }),
    ]);
  }

  function button(label: string, onclick: () => void, disabled = false) {
    return m('button.btn-flat', { type: 'button', onclick, disabled }, label);
  }

  return {
    oninit({ attrs }) {
      void run(attrs.client, { action: 'list' });
    },
    oncreate({ attrs }) {
      const client = attrs.client;
      timer = window.setInterval(async () => {
        if (busy) return;
        if (!job) {
          if (folders.length > 0) {
            try {
              const response = await client.manageWatchedFolders({ action: 'list' });
              if (alive && !busy) {
                folders = response.folders;
                m.redraw();
              }
            } catch {
              // Keep the last known state; an explicit command surfaces failures.
            }
          }
          return;
        }
        busy = true;
        const jobId = job;
        try {
          const response = await client.manageWatchedFolders({ action: 'collect', jobId });
          if (!alive) return;
          if (response.preview) {
            preview = response.preview;
            assignments = preview.moves.map((item) => ({ ...item }));
            for (const item of preview.destinations) {
              if (!destinations.has(item.folder)) destinations.set(item.folder, item.description);
            }
            for (const item of assignments) {
              if (!destinations.has(item.folder)) destinations.set(item.folder, '');
            }
            omitted = new Set();
            job = undefined;
          }
        } catch (failure) {
          previewError = failure instanceof Error ? failure.message : String(failure);
          job = undefined;
        } finally {
          busy = false;
          if (alive) m.redraw();
        }
      }, 1500);
    },
    onremove({ attrs }) {
      alive = false;
      window.clearInterval(timer);
      if (job)
        void attrs.client.manageWatchedFolders({ action: 'cancel', jobId: job }).catch(() => {});
    },
    view({ attrs }) {
      const { client, paneFolders } = attrs;
      const activeRoot = root;
      const watched = folders.find((folder) => folder.root.uri === activeRoot?.uri);
      const grouped = new Map<string, ApprovedMove[]>(
        [...destinations.keys()].sort((a, b) => a.localeCompare(b)).map((folder) => [folder, []]),
      );
      for (const item of assignments) grouped.get(item.folder)?.push(item);
      const selected = assignments.filter((item) => !omitted.has(item.source.uri));
      const description = (folder: string) =>
        input(
          'What files belong here?',
          destinations.get(folder) ?? '',
          (value) => {
            destinations.set(folder, value);
          },
          { maxlength: 400, placeholder: 'For example, purchase receipts and proofs of payment' },
        );
      const existingFolders = preview?.existingFolders ?? watched?.existingFolders;
      const folderLabel = (folder: string) =>
        existingFolders
          ? `${folder} · ${existingFolders.includes(folder) ? 'Existing folder' : 'New folder'}`
          : folder;
      const addDestination = [
        input('New destination folder', newDestination, (value) => {
          newDestination = value;
        }),
        button(
          'Add destination',
          () => {
            destinations.set(newDestination.trim(), '');
            newDestination = '';
          },
          !newDestination.trim() ||
            [...destinations.keys()].some(
              (folder) => folder.toLowerCase() === newDestination.trim().toLowerCase(),
            ),
        ),
      ];
      return m('section', [
        m('h4.fm-settings-section-heading', 'Automatic filing'),
        error ? m('p[role=alert]', error) : undefined,
        folders.length > 0
          ? [
              m('h5', 'Configured folders'),
              folders.map((folder) =>
                button(name(folder.root), () => open(folder.root), busy || Boolean(job)),
              ),
            ]
          : undefined,
        m('h5', 'Folders open in panes'),
        (['left', 'right'] as const).map((side) => {
          const location = paneFolders[side];
          if (!location) return undefined;
          const label = t('pane', side === 'left' ? 'leftPane' : 'rightPane');
          return m(
            'button.btn-flat',
            {
              type: 'button',
              disabled: busy || Boolean(job),
              title: location.uri,
              onclick: () => open(location),
            },
            `${label}: ${name(location)}`,
          );
        }),
        activeRoot
          ? [
              m('p', activeRoot.uri),
              input(
                'Keep files in place for (hours)',
                String(hours),
                (value) => {
                  hours = Number(value);
                },
                { type: 'number', min: 0, max: 8760, step: 1 },
              ),
              m('label', [
                m('input[type=checkbox]', {
                  checked: paused,
                  onchange: () => {
                    paused = !paused;
                  },
                }),
                m('span', 'Pause filing'),
              ]),
              m('h5', 'Content classification'),
              m(
                'p',
                'Describe the destinations to classify new local files by their opening text. Metadata rules apply when no destinations have descriptions.',
              ),
              m('label', [
                m('input[type=checkbox]', {
                  checked: useEmbeddings,
                  onchange: () => {
                    useEmbeddings = !useEmbeddings;
                  },
                }),
                m('span', 'Use the active Semantic embedding model when available'),
              ]),
              m(
                'p',
                m('label', [
                  m('input[type=checkbox]', {
                    checked: allowCloud,
                    onchange: () => {
                      allowCloud = !allowCloud;
                    },
                  }),
                  m('span', 'Allow automatic filing to send excerpts to cloud models'),
                ]),
              ),
              !preview
                ? [
                    [...grouped.keys()].map((folder) =>
                      m('details.fm-filing-preview-folder', { key: folder }, [
                        m('summary', folderLabel(folder)),
                        description(folder),
                        button('Remove destination', () => {
                          destinations.delete(folder);
                        }),
                      ]),
                    ),
                    addDestination,
                  ]
                : undefined,
              m('h5', 'Metadata rules'),
              rules.map((rule, index) =>
                m('.row', [
                  input('Extension', rule.extension ?? '', (value) => {
                    rule.extension = value || null;
                  }),
                  input('MIME type', rule.contentType ?? '', (value) => {
                    rule.contentType = value || null;
                  }),
                  input(
                    'Minimum bytes',
                    String(rule.minimumBytes ?? ''),
                    (value) => {
                      rule.minimumBytes = value ? Number(value) : null;
                    },
                    { type: 'number', min: 0 },
                  ),
                  input('Destination folder', rule.folder, (value) => {
                    rule.folder = value;
                  }),
                  button(
                    'Move rule up',
                    () => {
                      const previous = rules[index - 1];
                      if (previous) rules.splice(index - 1, 2, rule, previous);
                    },
                    index === 0,
                  ),
                  button('Remove rule', () => {
                    rules.splice(index, 1);
                  }),
                ]),
              ),
              button('Add rule', () => {
                rules.push({ folder: '' });
              }),
              m('h5', 'Initial cleanup'),
              m(
                'p',
                'The configured chat model receives file names, types, and short opening excerpts from supported local documents. Review the proposed moves before saving.',
              ),
              button(
                'Suggest a folder structure',
                () => {
                  void run(client, { action: 'preview', root: activeRoot });
                },
                busy || Boolean(job),
              ),
              previewError
                ? m('p.fm-settings-save-error[role=alert]', [
                    'Could not suggest a folder structure. ',
                    previewError,
                  ])
                : undefined,
              job
                ? [
                    m('p[role=status]', 'Reviewing the folder…'),
                    button(
                      'Cancel scan',
                      () => {
                        const jobId = job;
                        if (jobId) {
                          job = undefined;
                          void run(client, { action: 'cancel', jobId });
                        }
                      },
                      busy,
                    ),
                  ]
                : undefined,
              preview
                ? [
                    assignments.length === 0
                      ? m(
                          'p[role=status]',
                          preview.unmatched.length
                            ? 'The model did not suggest a folder for any of the files it reviewed.'
                            : preview.unprocessed.length
                              ? 'No files fit within the chat model’s input budget.'
                              : 'No eligible files were found at the top level of this folder.',
                        )
                      : undefined,
                    grouped.size > 0
                      ? [
                          m(
                            'p',
                            'Expand a folder to review its files or choose another destination.',
                          ),
                          [...grouped].map(([folder, items]) =>
                            m('details.fm-filing-preview-folder', { key: folder }, [
                              m(
                                'summary',
                                `${folderLabel(folder)} (${items.filter((item) => !omitted.has(item.source.uri)).length})`,
                              ),
                              description(folder),
                              items.length === 0
                                ? button('Remove destination', () => {
                                    destinations.delete(folder);
                                  })
                                : undefined,
                              m(
                                'ul',
                                items.map((item) =>
                                  m('li.fm-filing-preview-file', { key: item.source.uri }, [
                                    m('label', [
                                      m('input[type=checkbox]', {
                                        checked: !omitted.has(item.source.uri),
                                        onchange: () => {
                                          if (!omitted.delete(item.source.uri)) {
                                            omitted.add(item.source.uri);
                                          }
                                        },
                                      }),
                                      m('span', name(item.source)),
                                    ]),
                                    ' ',
                                    m(
                                      'select.browser-default',
                                      {
                                        'aria-label': `Destination for ${name(item.source)}`,
                                        value: folder,
                                        onchange: (event: Event) => {
                                          item.folder = (event.target as HTMLSelectElement).value;
                                        },
                                      },
                                      [...grouped.keys()].map((destination) =>
                                        m('option', { value: destination }, destination),
                                      ),
                                    ),
                                  ]),
                                ),
                              ),
                            ]),
                          ),
                          addDestination,
                        ]
                      : addDestination,
                    preview.unmatched.length
                      ? m('details', [
                          m('summary', `No match (${preview.unmatched.length})`),
                          m(
                            'ul',
                            preview.unmatched.map((item) => m('li', name(item))),
                          ),
                        ])
                      : undefined,
                    preview.unprocessed.length
                      ? m('details', [
                          m(
                            'summary',
                            `Outside the model’s input budget (${preview.unprocessed.length})`,
                          ),
                          m(
                            'ul',
                            preview.unprocessed.map((item) => m('li', name(item))),
                          ),
                        ])
                      : undefined,
                  ]
                : undefined,
              button(
                selected.length
                  ? 'Approve moves and save'
                  : watched
                    ? 'Save filing settings'
                    : 'Enable automatic filing',
                () => {
                  void run(client, {
                    action: 'save',
                    root: activeRoot,
                    delayHours: hours,
                    paused,
                    rules,
                    classification: {
                      destinations: [...destinations]
                        .filter(([, text]) => text.trim())
                        .map(([folder, text]) => ({ folder, description: text.trim() })),
                      useEmbeddings,
                      allowCloud,
                    },
                    approved: selected,
                  });
                },
                busy || Boolean(job) || !Number.isInteger(hours) || hours < 0 || hours > 8760,
              ),
              watched
                ? button(
                    'Remove from automatic filing',
                    () => {
                      void run(client, { action: 'remove', root: activeRoot });
                    },
                    busy || Boolean(job),
                  )
                : undefined,
              watched?.error ? m('p[role=alert]', watched.error) : undefined,
              watched?.needsReview?.length
                ? m('details', [
                    m('summary', `Needs review (${watched.needsReview.length})`),
                    m(
                      'ul',
                      watched.needsReview.map((item) =>
                        m('li', `${name(item.source)} · ${item.reason}`),
                      ),
                    ),
                  ])
                : undefined,
              watched?.pending.length
                ? [
                    m('h5', 'Pending filing'),
                    m(
                      'ul',
                      watched.pending.map((item) =>
                        m('li', [
                          `${name(item.assignment.source)} → ${item.assignment.folder} · `,
                          item.error ?? new Date(item.dueAt).toLocaleString(),
                          item.reason ? ` · ${item.reason}` : undefined,
                        ]),
                      ),
                    ),
                  ]
                : undefined,
            ]
          : undefined,
      ]);
    },
  };
};
