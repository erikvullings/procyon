import m, { type FactoryComponent } from 'mithril';
import { t } from '../../i18n';
import { formatNumber } from '../../i18n/format';
import type {
  PhotoSidecarNaming,
  PhotoWriteBackFieldKind,
  PhotoWriteBackPhoto,
  PhotoWriteBackTarget,
} from '../../models';
import {
  canStartWriteBack,
  needsEmbeddedAcknowledgement,
  type PhotoWriteBackFormOptions,
  type PhotoWriteBackState,
  refusalKey,
  summarizeWriteBack,
  warningKey,
} from './photo-write-back-state';

export interface PhotoWriteBackViewAttrs {
  readonly state: PhotoWriteBackState;
  /** Whether "OneDrive description" is offered (a photo of the selection is on a OneDrive). */
  readonly descriptionSupported: boolean;
  readonly onOptions: (change: Partial<PhotoWriteBackFormOptions>) => void;
  readonly onStart: () => void;
  readonly onClose: () => void;
}

const FIELD_KEYS = {
  description: 'fieldDescription',
  tag: 'fieldTag',
  hierarchicalTag: 'fieldHierarchicalTag',
  person: 'fieldPerson',
  face: 'fieldFace',
} as const satisfies Record<PhotoWriteBackFieldKind, string>;

function fileName(uri: string): string {
  const last =
    uri
      .split('/')
      .filter((part) => part !== '')
      .at(-1) ?? uri;
  try {
    return decodeURIComponent(last);
  } catch {
    return last;
  }
}

function fieldKinds(kinds: readonly PhotoWriteBackFieldKind[]): string {
  return [...new Set(kinds)].map((kind) => t('photoWriteBack', FIELD_KEYS[kind])).join(', ');
}

function targetOption(
  state: PhotoWriteBackState,
  target: PhotoWriteBackTarget,
  label: string,
  onOptions: PhotoWriteBackViewAttrs['onOptions'],
) {
  return m('label.photo-write-back__target', [
    m('input', {
      type: 'radio',
      name: 'photo-write-back-target',
      value: target,
      checked: state.options.target === target,
      onchange: () => onOptions({ target }),
    }),
    ` ${label}`,
  ]);
}

function optionsBlock(attrs: PhotoWriteBackViewAttrs) {
  const { state, onOptions } = attrs;
  const { options } = state;
  const acknowledge = options.target === 'embedded' && needsEmbeddedAcknowledgement(state.preview);
  return m('fieldset.photo-write-back__options', [
    m('legend', t('photoWriteBack', 'targetLabel')),
    targetOption(state, 'sidecar', t('photoWriteBack', 'targetSidecar'), onOptions),
    targetOption(state, 'embedded', t('photoWriteBack', 'targetEmbedded'), onOptions),
    attrs.descriptionSupported
      ? targetOption(
          state,
          'providerDescription',
          t('photoWriteBack', 'targetDescription'),
          onOptions,
        )
      : undefined,
    options.target === 'sidecar'
      ? m('label.photo-write-back__naming', [
          `${t('photoWriteBack', 'namingLabel')} `,
          m(
            'select',
            {
              value: options.sidecarNaming,
              onchange: (event: Event) =>
                onOptions({
                  sidecarNaming: (event.target as HTMLSelectElement).value as PhotoSidecarNaming,
                }),
            },
            [
              m('option', { value: 'photoNameXmp' }, t('photoWriteBack', 'namingPhotoName')),
              m('option', { value: 'stemXmp' }, t('photoWriteBack', 'namingStem')),
            ],
          ),
        ])
      : undefined,
    options.target === 'embedded'
      ? m('p.photo-write-back__note', { role: 'note' }, [
          t('photoWriteBack', 'embeddedNote'),
          ' ',
          t('photoWriteBack', 'embeddedRaw'),
        ])
      : undefined,
    acknowledge
      ? m('label.photo-write-back__acknowledge', [
          m('input', {
            type: 'checkbox',
            checked: options.acceptEmbeddedWarning,
            onchange: (event: Event) =>
              onOptions({ acceptEmbeddedWarning: (event.target as HTMLInputElement).checked }),
          }),
          ` ${t('photoWriteBack', 'embeddedCloudWarning')}`,
        ])
      : undefined,
    m('label.photo-write-back__tags', [
      m('input', {
        type: 'checkbox',
        checked: options.includeGeneratedTags,
        onchange: (event: Event) =>
          onOptions({ includeGeneratedTags: (event.target as HTMLInputElement).checked }),
      }),
      ` ${t('photoWriteBack', 'includeTags')}`,
    ]),
    options.includeGeneratedTags
      ? m('label.photo-write-back__score', [
          t('photoWriteBack', 'minScore', { score: formatNumber(options.minTagScore, 2) }),
          ' ',
          m('input', {
            type: 'range',
            min: 0,
            max: 1,
            step: 0.05,
            value: options.minTagScore,
            oninput: (event: Event) =>
              onOptions({ minTagScore: Number((event.target as HTMLInputElement).value) }),
          }),
        ])
      : undefined,
    options.target === 'providerDescription'
      ? undefined
      : m('label.photo-write-back__backup', [
          m('input', {
            type: 'checkbox',
            checked: options.keepBackup,
            onchange: (event: Event) =>
              onOptions({ keepBackup: (event.target as HTMLInputElement).checked }),
          }),
          ` ${t('photoWriteBack', 'keepBackup')}`,
        ]),
  ]);
}

function rowDetails(photo: PhotoWriteBackPhoto) {
  if (photo.status === 'refused') {
    return m('span.photo-write-back__refusal', t('photoWriteBack', refusalKey(photo.refusal)));
  }
  if (photo.status === 'nothingToWrite') return t('photoWriteBack', 'nothingToWrite');
  return [
    m('span.photo-write-back__add', [
      `${t('photoWriteBack', 'adds')} `,
      photo.fields
        .map((field) => `${t('photoWriteBack', FIELD_KEYS[field.field])}: ${field.value}`)
        .join('; '),
    ]),
    photo.keptFields.length > 0
      ? m('div.photo-write-back__kept', [
          `${t('photoWriteBack', 'kept')} `,
          fieldKinds(photo.keptFields),
        ])
      : undefined,
  ];
}

function previewTable(state: PhotoWriteBackState) {
  const preview = state.preview;
  if (preview === undefined) return undefined;
  const summary = summarizeWriteBack(preview);
  return m('div.photo-write-back__preview', [
    m(
      'p.photo-write-back__summary',
      { role: 'status' },
      t('photoWriteBack', 'summary', {
        ready: summary.ready,
        nothing: summary.nothingToWrite,
        refused: summary.refused,
      }),
    ),
    m('table.photo-write-back__table', [
      m(
        'thead',
        m('tr', [
          m('th', t('photoWriteBack', 'columnPhoto')),
          m('th', t('photoWriteBack', 'columnChanges')),
          m('th', t('photoWriteBack', 'columnNotes')),
        ]),
      ),
      m(
        'tbody',
        preview.photos.map((photo) =>
          m('tr', { key: photo.photo.uri, class: `photo-write-back__row--${photo.status}` }, [
            m('td', { title: photo.photo.uri }, fileName(photo.photo.uri)),
            m('td', rowDetails(photo)),
            m('td', [
              photo.warnings.map((warning) =>
                m('div.photo-write-back__warning', t('photoWriteBack', warningKey(warning))),
              ),
              photo.alreadyWritten.length > 0
                ? m('div', [
                    `${t('photoWriteBack', 'alreadyWritten')} `,
                    fieldKinds(photo.alreadyWritten),
                  ])
                : undefined,
              photo.targetExists && photo.status === 'ready'
                ? m('div', t('photoWriteBack', 'mergeIntoExisting'))
                : undefined,
            ]),
          ]),
        ),
      ),
    ]),
  ]);
}

function startedBlock(state: PhotoWriteBackState) {
  return m('div.photo-write-back__started', { role: 'status' }, [
    m('p', t('photoWriteBack', 'started', { count: state.started })),
    state.leftOut.length > 0
      ? m('div.photo-write-back__left-out', [
          m('p', t('photoWriteBack', 'leftOut', { count: state.leftOut.length })),
          m(
            'ul',
            state.leftOut.map((photo) =>
              m('li', { key: photo.photo.uri }, [
                `${fileName(photo.photo.uri)} — `,
                photo.status === 'refused'
                  ? t('photoWriteBack', refusalKey(photo.refusal))
                  : t('photoWriteBack', 'nothingToWrite'),
              ]),
            ),
          ),
        ])
      : undefined,
  ]);
}

/** The "Write annotations to files…" dialog (task 0428, piece B). */
export const PhotoWriteBackView: FactoryComponent<PhotoWriteBackViewAttrs> = () => ({
  view: ({ attrs }) => {
    const { state } = attrs;
    return m(
      'section.duplicate-review.photo-write-back',
      { 'aria-label': t('photoWriteBack', 'title') },
      [
        m('header.duplicate-review__header', [
          m('h2', t('photoWriteBack', 'title')),
          m(
            'span.duplicate-review__summary',
            t('photoWriteBack', 'selection', { count: state.photos.length }),
          ),
          m(
            'button.duplicate-review__close',
            { type: 'button', onclick: () => attrs.onClose() },
            t('button', 'close'),
          ),
        ]),
        state.error === undefined
          ? undefined
          : m('p.duplicate-review__error', { role: 'alert' }, state.error),
        state.phase === 'started'
          ? startedBlock(state)
          : [
              m('p.photo-write-back__intro', t('photoWriteBack', 'intro')),
              optionsBlock(attrs),
              state.previewing ? m('p', t('photoWriteBack', 'previewing')) : undefined,
              previewTable(state),
              m(
                'button.photo-write-back__start',
                {
                  type: 'button',
                  disabled: !canStartWriteBack(state),
                  onclick: () => attrs.onStart(),
                },
                t('photoWriteBack', 'start'),
              ),
            ],
      ],
    );
  },
});
