import m, { type FactoryComponent } from 'mithril';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { t } from '../../i18n';
import type { ArchiveCreateOptions, ArchiveFormat, Location } from '../../models';
import { affectedItems } from './affected-items';
import { focusAndSelect } from './focus-select';

export type { ArchiveFormat };

/** File-name ending per format, the same ones the backend infers the format from. */
const EXTENSIONS: Readonly<Record<ArchiveFormat, string>> = {
  zip: '.zip',
  sevenZip: '.7z',
  tar: '.tar',
  tarGz: '.tar.gz',
  tarXz: '.tar.xz',
  tarZst: '.tar.zst',
};

/** Formats that take a 0–9 level; the others use one fixed setting. */
const LEVELLED: readonly ArchiveFormat[] = ['zip', 'tarGz', 'tarXz'];

/** Encryption is possible for ZIP and 7z only; tar has no such feature. */
const ENCRYPTABLE: readonly ArchiveFormat[] = ['zip', 'sevenZip'];

const MIN_VOLUME_MB = 1;

export interface ArchiveCreateDialogAttrs {
  readonly open: boolean;
  readonly moveSources: boolean;
  readonly sources?: readonly Location[];
  /** Name pre-filled (and selected) each time the dialog opens. */
  readonly suggestedName?: string;
  readonly onConfirm: (
    name: string,
    format: ArchiveFormat,
    compressionLevel?: number,
    options?: ArchiveCreateOptions,
  ) => void;
  readonly onCancel: () => void;
}

export function archiveFileName(
  name: string,
  format: ArchiveFormat,
): { readonly value?: string; readonly error?: string } {
  const trimmed = name.trim();
  if (!trimmed) return { error: t('archiveCreate', 'nameEnter') };
  if (trimmed.includes('/') || trimmed.includes('\\') || trimmed.includes('\0')) {
    return { error: t('archiveCreate', 'nameSingle') };
  }
  const extension = EXTENSIONS[format];
  return { value: trimmed.toLowerCase().endsWith(extension) ? trimmed : `${trimmed}${extension}` };
}

function blurActive(): void {
  const active = document.activeElement;
  if (active instanceof HTMLElement) active.blur();
}

/** Collects the archive filename, format, and ZIP compression level before packing. */
export const ArchiveCreateDialog: FactoryComponent<ArchiveCreateDialogAttrs> = () => {
  let name = '';
  let format: ArchiveFormat = 'zip';
  let compressionLevel = 6;
  let password = '';
  let encryptNames = false;
  let splitText = '';
  let storeCompressed = false;
  let wasOpen = false;
  let focusPending = false;

  /** Volume size in MB: `undefined` when empty, `NaN` when it is not a whole number of at least 1. */
  function splitMegabytes(): number | undefined {
    const text = splitText.trim();
    if (text === '') return undefined;
    const value = Number(text);
    return Number.isInteger(value) && value >= MIN_VOLUME_MB ? value : Number.NaN;
  }

  function options(): ArchiveCreateOptions | undefined {
    const encrypted = ENCRYPTABLE.includes(format) && password !== '';
    const split = splitMegabytes();
    const result: ArchiveCreateOptions = {
      ...(encrypted ? { password } : {}),
      ...(encrypted && format === 'sevenZip' && encryptNames ? { encryptNames: true } : {}),
      ...(split === undefined || Number.isNaN(split) ? {} : { splitMegabytes: split }),
      ...(format === 'zip' && storeCompressed ? { storeCompressed: true } : {}),
    };
    return Object.keys(result).length === 0 ? undefined : result;
  }

  function confirm(attrs: ArchiveCreateDialogAttrs): void {
    const result = archiveFileName(name, format);
    if (!result.value || Number.isNaN(splitMegabytes())) return;
    blurActive();
    attrs.onConfirm(
      result.value,
      format,
      LEVELLED.includes(format) ? compressionLevel : undefined,
      options(),
    );
  }

  return {
    onupdate: ({ attrs }) => {
      if (attrs.open && focusPending) {
        focusPending = false;
        focusAndSelect('archive-create-name', name);
      }
    },
    view: ({ attrs }) => {
      // Reset while rendering (not after) so the first frame, and an immediate Enter, already see
      // the suggested name; ModalPanel keeps this component mounted while closed.
      if (attrs.open && !wasOpen) {
        name = attrs.suggestedName ?? 'archive';
        format = 'zip';
        compressionLevel = 6;
        password = '';
        encryptNames = false;
        splitText = '';
        storeCompressed = false;
        focusPending = true;
      }
      wasOpen = attrs.open;
      const nameResult = archiveFileName(name, format);
      const splitInvalid = Number.isNaN(splitMegabytes());
      const encryptable = ENCRYPTABLE.includes(format);
      const cancel = () => {
        blurActive();
        attrs.onCancel();
      };
      return m(LazyModalPanel, {
        title: attrs.moveSources
          ? t('archiveCreate', 'moveTitle')
          : t('archiveCreate', 'createTitle'),
        className: 'fm-dense-modal',
        description: m('.fm-create-directory-field', [
          attrs.sources === undefined
            ? undefined
            : m('dl.fm-operation-confirmation-facts', affectedItems(attrs.sources)),
          m('label', [
            m('span', t('archiveCreate', 'nameLabel')),
            m('input#archive-create-name', {
              type: 'text',
              value: name,
              required: true,
              oninput: (event: InputEvent) => {
                name = (event.currentTarget as HTMLInputElement).value;
              },
              onkeydown: (event: KeyboardEvent) => {
                if (event.key === 'Escape') {
                  event.stopPropagation();
                  cancel();
                }
                if (event.key === 'Enter') {
                  event.preventDefault();
                  event.stopPropagation();
                  confirm(attrs);
                }
              },
            }),
          ]),
          m('label', [
            m('span', t('archiveCreate', 'formatLabel')),
            m(
              'select.browser-default',
              {
                value: format,
                onchange: (event: Event) => {
                  format = (event.currentTarget as HTMLSelectElement).value as ArchiveFormat;
                },
              },
              [
                m('option', { value: 'zip' }, t('archiveCreate', 'formatZip')),
                m('option', { value: 'sevenZip' }, t('archiveCreate', 'format7z')),
                m('option', { value: 'tar' }, t('archiveCreate', 'formatTar')),
                m('option', { value: 'tarGz' }, t('archiveCreate', 'formatTarGz')),
                m('option', { value: 'tarXz' }, t('archiveCreate', 'formatTarXz')),
                m('option', { value: 'tarZst' }, t('archiveCreate', 'formatTarZst')),
              ],
            ),
          ]),
          LEVELLED.includes(format)
            ? m('label', [
                m('span', t('archiveCreate', 'compressionLabel')),
                m(
                  'select.browser-default',
                  {
                    value: String(compressionLevel),
                    onchange: (event: Event) => {
                      compressionLevel = Number((event.currentTarget as HTMLSelectElement).value);
                    },
                  },
                  [
                    m('option', { value: '1' }, t('archiveCreate', 'compressionFast')),
                    m('option', { value: '6' }, t('archiveCreate', 'compressionNormal')),
                    m('option', { value: '9' }, t('archiveCreate', 'compressionMaximum')),
                  ],
                ),
              ])
            : m(
                '.fm-field-help',
                t(
                  'archiveCreate',
                  format === 'sevenZip'
                    ? 'compressionHelp7z'
                    : format === 'tar'
                      ? 'compressionHelpNone'
                      : 'compressionHelpZstd',
                ),
              ),
          format === 'zip'
            ? m('label', [
                m('input', {
                  type: 'checkbox',
                  checked: storeCompressed,
                  onchange: (event: Event) => {
                    storeCompressed = (event.currentTarget as HTMLInputElement).checked;
                  },
                }),
                m('span', t('archiveCreate', 'storeCompressed')),
              ])
            : undefined,
          encryptable
            ? m('label', [
                m('span', t('archiveCreate', 'passwordLabel')),
                m('input#archive-create-password', {
                  type: 'password',
                  autocomplete: 'new-password',
                  value: password,
                  oninput: (event: InputEvent) => {
                    password = (event.currentTarget as HTMLInputElement).value;
                  },
                }),
                m('.fm-field-help', t('archiveCreate', 'passwordHelp')),
              ])
            : undefined,
          format === 'sevenZip' && password !== ''
            ? m('label', [
                m('input', {
                  type: 'checkbox',
                  checked: encryptNames,
                  onchange: (event: Event) => {
                    encryptNames = (event.currentTarget as HTMLInputElement).checked;
                  },
                }),
                m('span', t('archiveCreate', 'encryptNames')),
              ])
            : undefined,
          m('label', [
            m('span', t('archiveCreate', 'splitLabel')),
            m('input#archive-create-split', {
              type: 'text',
              inputmode: 'numeric',
              value: splitText,
              oninput: (event: InputEvent) => {
                splitText = (event.currentTarget as HTMLInputElement).value;
              },
            }),
            m('.fm-field-help', t('archiveCreate', 'splitHelp')),
          ]),
          splitInvalid ? m('.fm-field-error', t('archiveCreate', 'splitInvalid')) : undefined,
          nameResult.error === undefined ? undefined : m('.fm-field-error', nameResult.error),
        ]),
        isOpen: attrs.open,
        closeOnEsc: true,
        onToggle: (open: boolean) => {
          if (!open) cancel();
        },
        buttons: [
          { label: t('button', 'cancel'), onclick: cancel },
          {
            label: attrs.moveSources ? t('archiveCreate', 'move') : t('archiveCreate', 'create'),
            disabled: !nameResult.value || splitInvalid,
            onclick: () => confirm(attrs),
          },
        ],
      });
    },
  };
};
