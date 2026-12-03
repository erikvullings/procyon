import m, { type FactoryComponent } from 'mithril';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { t } from '../../i18n';
import { type FileTag, TAG_COLORS, type TagColor } from '../../models/file-tags';
import { finderTagColorSwatch } from '../directory-table/finder-tag-colors';

/** How many of the selected entries carry a tag. */
export type ColorTagState = 'all' | 'some' | 'none';

export interface ColorTagsDialogAttrs {
  readonly open: boolean;
  /** One entry's name, or empty when several are selected. */
  readonly entryName: string;
  readonly count: number;
  readonly tags: readonly FileTag[];
  /** Per tag id: how many selected entries carry it. */
  readonly states: Readonly<Record<string, ColorTagState>>;
  /** Last failure (duplicate name, ...), shown under the list. */
  readonly error: string | undefined;
  readonly onToggle: (tagId: string) => void;
  readonly onCreate: (name: string, color: TagColor) => void;
  readonly onUpdate: (tagId: string, name: string, color: TagColor) => void;
  readonly onDelete: (tagId: string) => void;
  readonly onClose: () => void;
}

const swatchStyle = (color: TagColor) => ({
  '--fm-color-tag': finderTagColorSwatch(color) ?? 'transparent',
});

function colorPicker(selected: TagColor, onPick: (color: TagColor) => void): m.Children {
  return m(
    '.fm-color-tag-palette',
    { role: 'radiogroup' },
    TAG_COLORS.map((color) =>
      m('button.fm-color-tag-swatch.is-all.fm-color-tag-choice', {
        key: color,
        type: 'button',
        role: 'radio',
        title: t('fileTags', color),
        'aria-label': t('fileTags', color),
        'aria-checked': color === selected ? 'true' : 'false',
        class: color === selected ? 'is-selected' : '',
        style: swatchStyle(color),
        onclick: () => onPick(color),
      }),
    ),
  );
}

/** Modal that manages Procyon's own named tags and applies them to the selection (task 0330).
 * Clicking a tag toggles it on the selection at once (a tag only some entries carry shows as
 * mixed and a click gives it to all); the pencil edits its name and colour, the bin deletes it,
 * and the last row creates a new tag. Draft text and the row being edited are view-local. */
export const ColorTagsDialog: FactoryComponent<ColorTagsDialogAttrs> = () => {
  /** Tag id being edited, `'new'` for the create row, else `undefined`. */
  let editing: string | undefined;
  let draftName = '';
  let draftColor: TagColor = 'blue';
  let confirmingDelete: string | undefined;

  const startEdit = (id: string, name: string, color: TagColor): void => {
    editing = id;
    draftName = name;
    draftColor = color;
    confirmingDelete = undefined;
  };

  const editor = (attrs: ColorTagsDialogAttrs): m.Children => {
    const id = editing;
    if (id === undefined) return undefined;
    const submit = (): void => {
      const name = draftName.trim();
      if (name === '') return;
      if (id === 'new') attrs.onCreate(name, draftColor);
      else attrs.onUpdate(id, name, draftColor);
      editing = undefined;
    };
    return m('.fm-color-tag-editor', [
      m('input.fm-color-tag-name-input', {
        type: 'text',
        maxlength: 40,
        value: draftName,
        placeholder: t('fileTags', 'namePlaceholder'),
        'aria-label': t('fileTags', 'namePlaceholder'),
        oninput: (event: InputEvent) => {
          draftName = (event.target as HTMLInputElement).value;
        },
        onkeydown: (event: KeyboardEvent) => {
          if (event.key === 'Enter') {
            event.preventDefault();
            event.stopPropagation();
            submit();
          }
        },
        oncreate: (vnode: m.VnodeDOM) => (vnode.dom as HTMLInputElement).focus(),
      }),
      colorPicker(draftColor, (color) => {
        draftColor = color;
      }),
      m('.fm-color-tag-editor-actions', [
        m('button', { type: 'button', disabled: draftName.trim() === '', onclick: submit }, [
          id === 'new' ? t('fileTags', 'create') : t('fileTags', 'save'),
        ]),
        m(
          'button',
          {
            type: 'button',
            onclick: () => {
              editing = undefined;
            },
          },
          t('fileTags', 'cancel'),
        ),
      ]),
    ]);
  };

  return {
    view: ({ attrs }) =>
      m(LazyModalPanel, {
        title:
          attrs.count === 1
            ? t('fileTags', 'title', { name: attrs.entryName })
            : t('fileTags', 'titleMany', { count: attrs.count }),
        className: 'fm-dense-modal',
        description: m('.fm-color-tags', [
          attrs.tags.length === 0 && editing !== 'new'
            ? m('p.fm-color-tags-empty', t('fileTags', 'empty'))
            : m(
                'ul.fm-color-tags-list',
                attrs.tags.map((tag) => {
                  const state = attrs.states[tag.id] ?? 'none';
                  if (editing === tag.id) return m('li', { key: tag.id }, editor(attrs));
                  return m('li.fm-color-tag-row', { key: tag.id }, [
                    m(
                      'button.fm-color-tag-option',
                      {
                        type: 'button',
                        'aria-pressed':
                          state === 'all' ? 'true' : state === 'some' ? 'mixed' : 'false',
                        onclick: () => attrs.onToggle(tag.id),
                      },
                      [
                        m('span.fm-color-tag-swatch', {
                          class: `is-${state}`,
                          style: swatchStyle(tag.color),
                        }),
                        m('span.fm-color-tag-name', tag.name),
                        state === 'some' && m('span.fm-color-tag-mixed', t('fileTags', 'mixed')),
                      ],
                    ),
                    m(
                      'button.fm-color-tag-action',
                      {
                        type: 'button',
                        title: t('fileTags', 'edit'),
                        'aria-label': t('fileTags', 'edit'),
                        onclick: () => startEdit(tag.id, tag.name, tag.color),
                      },
                      '✎',
                    ),
                    confirmingDelete === tag.id
                      ? m(
                          'button.fm-color-tag-action.is-danger',
                          {
                            type: 'button',
                            onclick: () => {
                              confirmingDelete = undefined;
                              attrs.onDelete(tag.id);
                            },
                          },
                          t('fileTags', 'confirmDelete'),
                        )
                      : m(
                          'button.fm-color-tag-action',
                          {
                            type: 'button',
                            title: t('fileTags', 'delete'),
                            'aria-label': t('fileTags', 'delete'),
                            onclick: () => {
                              confirmingDelete = tag.id;
                            },
                          },
                          '🗑',
                        ),
                  ]);
                }),
              ),
          editing === 'new'
            ? editor(attrs)
            : m(
                'button.fm-color-tag-new',
                { type: 'button', onclick: () => startEdit('new', '', draftColor) },
                `+ ${t('fileTags', 'new')}`,
              ),
          attrs.error !== undefined && m('p.fm-color-tags-error', { role: 'alert' }, attrs.error),
        ]),
        isOpen: attrs.open,
        closeOnEsc: true,
        onToggle: (open: boolean) => {
          if (!open) {
            editing = undefined;
            confirmingDelete = undefined;
            attrs.onClose();
          }
        },
        buttons: [{ label: t('fileTags', 'done'), onclick: () => attrs.onClose() }],
      }),
  };
};
