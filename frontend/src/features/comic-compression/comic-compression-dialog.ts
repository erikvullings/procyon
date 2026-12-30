import m, { type FactoryComponent } from 'mithril';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { tickBox } from '../../components/tick-box';
import { t } from '../../i18n';
import type { ComicCompression, Location } from '../../models';
import {
  buildComicCompression,
  type ComicCompressionForm,
  defaultComicForm,
} from './comic-compression';

/** The selected comics and folders the operation will search. */
export interface ComicCompressionRequest {
  readonly sources: readonly Location[];
}

export interface ComicCompressionDialogAttrs {
  readonly request: ComicCompressionRequest | undefined;
  readonly onApply: (options: ComicCompression) => void;
  readonly onCancel: () => void;
}

type NumberField = 'quality' | 'targetHeight' | 'maxDimension' | 'minSavings';

function blurActive(): void {
  const active = document.activeElement;
  if (active instanceof HTMLElement) active.blur();
}

/** "Compress comics…" modal (task 0562): the library's options, with overwrite always keeping the original. */
export const ComicCompressionDialog: FactoryComponent<ComicCompressionDialogAttrs> = () => {
  let form: ComicCompressionForm = defaultComicForm();
  let wasOpen = false;

  const update = (patch: Partial<ComicCompressionForm>): void => {
    form = { ...form, ...patch };
  };

  function numberInput(field: NumberField, step: number): m.Children {
    return m('input', {
      type: 'number',
      step,
      value: form[field],
      oninput: (event: InputEvent) =>
        update({ [field]: (event.currentTarget as HTMLInputElement).value }),
    });
  }

  function select<T extends string>(
    value: T,
    options: readonly { value: T; label: string }[],
    onChange: (value: T) => void,
  ): m.Children {
    return m(
      'select.browser-default',
      {
        value,
        onchange: (event: Event) => onChange((event.currentTarget as HTMLSelectElement).value as T),
      },
      options.map((option) =>
        m('option', { value: option.value, selected: option.value === value }, option.label),
      ),
    );
  }

  function row(label: string, input: m.Children): m.Children {
    return m('.fm-image-edit-row', [
      m('label.fm-create-directory-field', [m('span', label), input]),
    ]);
  }

  function apply(attrs: ComicCompressionDialogAttrs): void {
    const options = buildComicCompression(form);
    if (options === undefined) return;
    blurActive();
    attrs.onApply(options);
  }

  function cancel(attrs: ComicCompressionDialogAttrs): void {
    blurActive();
    attrs.onCancel();
  }

  return {
    onupdate: ({ attrs }) => {
      const open = attrs.request !== undefined;
      if (open && !wasOpen) form = defaultComicForm();
      wasOpen = open;
    },
    view: ({ attrs }) => {
      const options = buildComicCompression(form);
      const count = attrs.request?.sources.length ?? 0;
      return m(LazyModalPanel, {
        title: t('comicCompression', 'title'),
        className: 'fm-dense-modal',
        description: m('.fm-image-edit', [
          m('p', t('comicCompression', 'files', count)),
          row(t('comicCompression', 'quality'), numberInput('quality', 1)),
          row(t('comicCompression', 'targetHeight'), numberInput('targetHeight', 1)),
          row(t('comicCompression', 'maxDimension'), numberInput('maxDimension', 1)),
          row(
            t('comicCompression', 'resizeMode'),
            select(
              form.resizeMode,
              [
                { value: 'height', label: t('comicCompression', 'resizeHeight') },
                { value: 'width', label: t('comicCompression', 'resizeWidth') },
                { value: 'largest', label: t('comicCompression', 'resizeLargest') },
                { value: 'smallest', label: t('comicCompression', 'resizeSmallest') },
              ],
              (resizeMode) => update({ resizeMode }),
            ),
          ),
          row(
            t('comicCompression', 'format'),
            select(
              form.format,
              [
                { value: 'webp', label: t('comicCompression', 'formatWebp') },
                { value: 'png', label: t('comicCompression', 'formatPng') },
                { value: 'jpeg', label: t('comicCompression', 'formatJpeg') },
              ],
              (format) => update({ format }),
            ),
          ),
          row(
            t('comicCompression', 'landscape'),
            select(
              form.landscape,
              [
                { value: 'keep', label: t('comicCompression', 'landscapeKeep') },
                { value: 'split', label: t('comicCompression', 'landscapeSplit') },
                { value: 'rotate', label: t('comicCompression', 'landscapeRotate') },
              ],
              (landscape) => update({ landscape }),
            ),
          ),
          row(t('comicCompression', 'minSavings'), numberInput('minSavings', 0.5)),
          tickBox({
            className: 'fm-image-edit-check',
            checked: form.skipCompression,
            onToggle: (skipCompression) => update({ skipCompression }),
            label: t('comicCompression', 'skipCompression'),
          }),
          row(
            t('comicCompression', 'output'),
            select(
              form.output,
              [
                { value: 'copy', label: t('comicCompression', 'outputCopy') },
                { value: 'overwrite', label: t('comicCompression', 'outputOverwrite') },
              ],
              (output) => update({ output }),
            ),
          ),
          form.output === 'copy'
            ? row(
                t('comicCompression', 'copyNaming'),
                select(
                  form.copyNaming,
                  [
                    { value: 'optimized', label: t('comicCompression', 'namingOptimized') },
                    { value: 'compressed', label: t('comicCompression', 'namingCompressed') },
                  ],
                  (copyNaming) => update({ copyNaming }),
                ),
              )
            : m('p.fm-image-edit-note', t('comicCompression', 'overwriteNote')),
          options === undefined
            ? m('.fm-field-error', t('comicCompression', 'invalid'))
            : undefined,
        ]),
        isOpen: attrs.request !== undefined,
        closeOnEsc: true,
        onToggle: (open: boolean) => {
          if (!open) cancel(attrs);
        },
        buttons: [
          { label: t('button', 'cancel'), onclick: () => cancel(attrs) },
          {
            label: t('comicCompression', 'apply'),
            disabled: options === undefined,
            onclick: () => apply(attrs),
          },
        ],
      });
    },
  };
};
