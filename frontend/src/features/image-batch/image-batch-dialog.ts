import m, { type FactoryComponent } from 'mithril';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { tickBox } from '../../components/tick-box';
import { t } from '../../i18n';
import type { ImageKeptField, ImagePreset, ImageTransform, Location } from '../../models';
import {
  DEFAULT_FORM,
  EMAIL_TRANSFORM,
  formFrom,
  type ImageBatchForm,
  transformOf,
} from './image-batch-form';

export interface ImageBatchRequest {
  readonly files: readonly { readonly location: Location; readonly name: string }[];
  /** Whether the host can write HEIC (`RuntimeCapabilities.heicImages`). */
  readonly heic?: boolean;
  /** The other pane's folder, offered as the place to write to. */
  readonly otherFolder?: Location;
}

export interface ImageBatchDialogAttrs {
  readonly request: ImageBatchRequest | undefined;
  readonly presets: readonly ImagePreset[];
  /** `destination` absent writes beside each original. */
  readonly onRun: (transform: ImageTransform, destination?: Location) => void;
  /** Saves (or with `undefined`, deletes) the preset of that name. */
  readonly onSavePreset: (name: string, transform: ImageTransform | undefined) => void;
  readonly onCancel: () => void;
}

const KEPT: readonly ImageKeptField[] = ['copyright', 'author', 'dateTaken'];

/** "Images: resize, convert, rotate…" (task 0536). Results are new files beside the originals. */
export const ImageBatchDialog: FactoryComponent<ImageBatchDialogAttrs> = () => {
  let form: ImageBatchForm = DEFAULT_FORM;
  let presetName = '';
  let selected = '';
  let toOtherFolder = false;

  const set = (patch: Partial<ImageBatchForm>): void => {
    form = { ...form, ...patch };
  };

  function choose<K extends keyof ImageBatchForm>(
    key: K,
    label: string,
    options: readonly (readonly [ImageBatchForm[K] & string, string])[],
  ): m.Vnode {
    return m('label.fm-create-directory-field', [
      m('span', label),
      m(
        'select.browser-default',
        {
          value: form[key],
          onchange: (event: Event) => {
            set({ [key]: (event.currentTarget as HTMLSelectElement).value });
          },
        },
        options.map(([value, text]) => m('option', { value, selected: value === form[key] }, text)),
      ),
    ]);
  }

  function text(
    label: string,
    value: string,
    onInput: (value: string) => void,
    type = 'text',
  ): m.Vnode {
    return m('label.fm-create-directory-field', [
      m('span', label),
      m('input.browser-default', {
        type,
        value,
        oninput: (event: Event) => onInput((event.currentTarget as HTMLInputElement).value),
      }),
    ]);
  }

  function presetsView(attrs: ImageBatchDialogAttrs): m.Vnode {
    const saved = attrs.presets.some((preset) => preset.name === selected);
    return m('label.fm-create-directory-field', [
      m('span', t('imageBatch', 'preset')),
      m(
        'select.browser-default',
        {
          value: selected,
          onchange: (event: Event) => {
            selected = (event.currentTarget as HTMLSelectElement).value;
            const preset = attrs.presets.find((candidate) => candidate.name === selected);
            if (preset !== undefined) {
              form = formFrom(preset.transform);
              presetName = preset.name;
            } else if (selected === ':email') {
              form = formFrom(EMAIL_TRANSFORM);
            }
          },
        },
        [
          m('option', { value: '' }, t('imageBatch', 'choosePreset')),
          m('option', { value: ':email' }, t('imageBatch', 'emailPreset')),
          attrs.presets.map((preset) => m('option', { value: preset.name }, preset.name)),
        ],
      ),
      saved
        ? m(
            'button.btn-flat',
            {
              type: 'button',
              onclick: () => {
                attrs.onSavePreset(selected, undefined);
                selected = '';
              },
            },
            t('imageBatch', 'deletePreset'),
          )
        : undefined,
    ]);
  }

  return {
    view: ({ attrs }) => {
      const transform = transformOf(form);
      return m(LazyModalPanel, {
        title: t('imageBatch', 'title'),
        className: 'fm-dense-modal',
        description:
          attrs.request === undefined
            ? undefined
            : m('.fm-image-batch', [
                m('p', t('imageBatch', 'files', attrs.request.files.length)),
                presetsView(attrs),
                choose('turn', t('imageBatch', 'turn'), [
                  ['none', t('imageBatch', 'unchanged')],
                  ['clockwise', t('imageBatch', 'clockwise')],
                  ['anticlockwise', t('imageBatch', 'anticlockwise')],
                  ['half', t('imageBatch', 'half')],
                  ['flipHorizontal', t('imageBatch', 'flipHorizontal')],
                  ['flipVertical', t('imageBatch', 'flipVertical')],
                ]),
                form.turn === 'none'
                  ? undefined
                  : tickBox({
                      className: 'fm-image-edit-check',
                      checked: form.rotatePixels,
                      onToggle: (rotatePixels) => set({ rotatePixels }),
                      label: t('imageBatch', 'rotatePixels'),
                    }),
                form.turn === 'none' || !form.rotatePixels
                  ? undefined
                  : choose('unaligned', t('imageBatch', 'unaligned'), [
                      ['reencode', t('imageBatch', 'unalignedReencode')],
                      ['orientationTag', t('imageBatch', 'unalignedTag')],
                    ]),
                choose('resizeMode', t('imageBatch', 'resize'), [
                  ['none', t('imageBatch', 'unchanged')],
                  ['longestSide', t('imageBatch', 'longestSide')],
                  ['width', t('imageBatch', 'width')],
                  ['height', t('imageBatch', 'height')],
                  ['percent', t('imageBatch', 'percent')],
                ]),
                form.resizeMode === 'none'
                  ? undefined
                  : [
                      text(
                        form.resizeMode === 'percent'
                          ? t('imageBatch', 'percentValue')
                          : t('imageBatch', 'pixels'),
                        form.resizeValue,
                        (resizeValue) => set({ resizeValue }),
                        'number',
                      ),
                      tickBox({
                        className: 'fm-image-edit-check',
                        checked: form.onlyShrink,
                        onToggle: (onlyShrink) => set({ onlyShrink }),
                        label: t('imageBatch', 'onlyShrink'),
                      }),
                    ],
                choose('format', t('imageBatch', 'format'), [
                  ['same', t('imageBatch', 'sameFormat')],
                  ['jpeg', 'JPEG'],
                  ['png', 'PNG'],
                  ['webp', 'WebP'],
                  ['tiff', 'TIFF'],
                  ['avif', 'AVIF'],
                  ...(attrs.request.heic === true ? ([['heic', 'HEIC']] as const) : []),
                ]),
                choose('color', t('imageBatch', 'color'), [
                  ['auto', t('imageBatch', 'colorAuto')],
                  ['srgb', t('imageBatch', 'colorSrgb')],
                  ['keep', t('imageBatch', 'colorKeep')],
                ]),
                text(
                  t('imageBatch', 'quality'),
                  String(form.quality),
                  (value) => set({ quality: Number(value) }),
                  'number',
                ),
                choose('metadata', t('imageBatch', 'metadata'), [
                  ['keep', t('imageBatch', 'keepMetadata')],
                  ['removeLocation', t('imageBatch', 'removeLocation')],
                  ['strip', t('imageBatch', 'strip')],
                ]),
                form.metadata === 'strip'
                  ? KEPT.map((field) =>
                      tickBox({
                        key: field,
                        className: 'fm-image-edit-check',
                        checked: form.keep.includes(field),
                        onToggle: (checked) =>
                          set({
                            keep: checked
                              ? [...form.keep, field]
                              : form.keep.filter((other) => other !== field),
                          }),
                        label: t('imageBatch', field),
                      }),
                    )
                  : undefined,
                text(t('imageBatch', 'suffix'), form.suffix, (suffix) => set({ suffix })),
                text(t('imageBatch', 'presetName'), presetName, (value) => {
                  presetName = value;
                }),
                m(
                  'button.btn-flat',
                  {
                    type: 'button',
                    disabled: transform === undefined || presetName.trim() === '',
                    onclick: () => {
                      if (transform === undefined) return;
                      selected = presetName.trim();
                      attrs.onSavePreset(selected, transform);
                    },
                  },
                  t('imageBatch', 'savePreset'),
                ),
                attrs.request.otherFolder === undefined
                  ? undefined
                  : tickBox({
                      className: 'fm-image-edit-check',
                      checked: toOtherFolder,
                      onToggle: (checked) => {
                        toOtherFolder = checked;
                      },
                      label: t('imageBatch', 'toOtherPane'),
                    }),
                m('p.fm-geo-hint', t('imageBatch', 'newFiles')),
              ]),
        isOpen: attrs.request !== undefined,
        closeOnEsc: true,
        onToggle: (open: boolean) => {
          if (!open) attrs.onCancel();
        },
        buttons: [
          { label: t('button', 'cancel'), onclick: attrs.onCancel },
          {
            label: t('imageBatch', 'run'),
            disabled: transform === undefined,
            onclick: () => {
              if (transform === undefined) return;
              attrs.onRun(transform, toOtherFolder ? attrs.request?.otherFolder : undefined);
            },
          },
        ],
      });
    },
  };
};
