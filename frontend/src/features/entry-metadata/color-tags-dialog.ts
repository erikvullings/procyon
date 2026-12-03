import m, { type FactoryComponent } from 'mithril';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { t } from '../../i18n';
import { TAG_COLORS, type TagColor } from '../../models/file-tags';
import { finderTagColorSwatch } from '../directory-table/finder-tag-colors';

/** How many of the selected entries carry a colour. */
export type ColorTagState = 'all' | 'some' | 'none';

/** The picker's states while nothing is selected (it is closed then). */
export const NO_COLOR_TAG_STATES: Readonly<Record<TagColor, ColorTagState>> = {
  red: 'none',
  orange: 'none',
  yellow: 'none',
  green: 'none',
  blue: 'none',
  purple: 'none',
  gray: 'none',
};

export interface ColorTagsDialogAttrs {
  readonly open: boolean;
  /** One entry's name, or empty when several are selected. */
  readonly entryName: string;
  readonly count: number;
  readonly states: Readonly<Record<TagColor, ColorTagState>>;
  /** Custom colour names, when the user gave any. */
  readonly names: Readonly<Partial<Record<TagColor, string>>>;
  readonly onToggle: (color: TagColor) => void;
  readonly onClose: () => void;
}

/** The label of a colour: its custom name, else the palette name. */
export function colorTagLabel(color: TagColor, names: Readonly<Partial<Record<TagColor, string>>>) {
  return names[color] ?? t('fileTags', color);
}

/** Modal that adds or removes Procyon's own colour tags on the selection (task 0330). A click
 * applies at once; a colour that only some of the entries carry is shown as mixed and a click
 * gives it to all of them. */
export const ColorTagsDialog: FactoryComponent<ColorTagsDialogAttrs> = () => ({
  view: ({ attrs }) =>
    m(LazyModalPanel, {
      title:
        attrs.count === 1
          ? t('fileTags', 'title', { name: attrs.entryName })
          : t('fileTags', 'titleMany', { count: attrs.count }),
      className: 'fm-dense-modal',
      description: m(
        'ul.fm-color-tags-list',
        TAG_COLORS.map((color) => {
          const state = attrs.states[color];
          return m('li', { key: color }, [
            m(
              'button.fm-color-tag-option',
              {
                type: 'button',
                'aria-pressed': state === 'all' ? 'true' : state === 'some' ? 'mixed' : 'false',
                onclick: () => attrs.onToggle(color),
              },
              [
                m('span.fm-color-tag-swatch', {
                  class: `is-${state}`,
                  style: { '--fm-color-tag': finderTagColorSwatch(color) ?? 'transparent' },
                }),
                m('span.fm-color-tag-name', colorTagLabel(color, attrs.names)),
                state === 'some' && m('span.fm-color-tag-mixed', t('fileTags', 'mixed')),
              ],
            ),
          ]);
        }),
      ),
      isOpen: attrs.open,
      closeOnEsc: true,
      onToggle: (open: boolean) => {
        if (!open) attrs.onClose();
      },
      buttons: [{ label: t('fileTags', 'done'), onclick: () => attrs.onClose() }],
    }),
});
