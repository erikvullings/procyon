import m, { type FactoryComponent } from 'mithril';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { tickBox } from '../../components/tick-box';
import { errorText, t } from '../../i18n';
import type { AudioTagEdit, AudioTagField, AudioTags, Location } from '../../models';
import {
  buildEdit,
  fileName,
  hasChanges,
  NUMBER_FIELDS,
  parseFileName,
  sharedValue,
  TEXT_FIELDS,
} from './tag-form';

export interface AudioTagsRequest {
  readonly locations: readonly Location[];
}

export interface AudioTagsDialogAttrs {
  readonly request: AudioTagsRequest | undefined;
  readonly load: (locations: readonly Location[]) => Promise<AudioTags[]>;
  readonly onRun: (sources: readonly Location[], edit: AudioTagEdit) => void;
  readonly onExtractCover: (location: Location) => void;
  readonly onCancel: () => void;
}

interface Form {
  typed: Partial<Record<AudioTagField, string>>;
  cover: string | null | undefined;
  pattern: string;
  numberTracks: boolean;
  backup: boolean;
}

const emptyForm = (): Form => ({
  typed: {},
  cover: undefined,
  pattern: '',
  numberTracks: false,
  backup: true,
});

async function toBase64(file: File): Promise<string> {
  const bytes = new Uint8Array(await file.arrayBuffer());
  let binary = '';
  for (let start = 0; start < bytes.length; start += 0x8000) {
    binary += String.fromCharCode(...bytes.subarray(start, start + 0x8000));
  }
  return btoa(binary);
}

/** The tag editor (task 0538). A field nobody touched is left as it is in every file. */
export const AudioTagsDialog: FactoryComponent<AudioTagsDialogAttrs> = () => {
  let shown: AudioTagsRequest | undefined;
  let form = emptyForm();
  let files: AudioTags[] | undefined;
  let unreadable = 0;
  let failure: string | undefined;

  const open = (attrs: AudioTagsDialogAttrs): void => {
    const request = attrs.request;
    shown = request;
    form = emptyForm();
    files = undefined;
    unreadable = 0;
    failure = undefined;
    if (request === undefined) return;
    void attrs
      .load(request.locations)
      .then((loaded) => {
        if (shown !== request) return;
        files = loaded.filter((file) => file.readable);
        unreadable = loaded.length - files.length;
        m.redraw();
      })
      .catch((error: unknown) => {
        if (shown !== request) return;
        failure = errorText(error);
        m.redraw();
      });
  };

  function field(all: readonly AudioTags[], name: AudioTagField, numeric: boolean): m.Vnode {
    const shared = sharedValue(all, name);
    return m('label.fm-create-directory-field', [
      m('span', t('audioTags', `f_${name}`)),
      m('input.browser-default', {
        type: 'text',
        inputmode: numeric ? 'numeric' : undefined,
        value: form.typed[name] ?? shared.value,
        placeholder: shared.mixed ? t('audioTags', 'mixed') : '',
        oninput: (event: Event) => {
          const { value } = event.currentTarget as HTMLInputElement;
          // Emptying a mixed field again leaves the files' own values, rather than clearing them.
          if (shared.mixed && value === '') delete form.typed[name];
          else form.typed[name] = value;
        },
      }),
    ]);
  }

  function cover(all: readonly AudioTags[], attrs: AudioTagsDialogAttrs): m.Children {
    const withCover = all.find((file) => file.hasCover);
    return m('.fm-audio-cover', [
      m('label.fm-create-directory-field', [
        m('span', t('audioTags', 'cover')),
        m('input', {
          type: 'file',
          accept: 'image/jpeg,image/png',
          'aria-label': t('audioTags', 'coverChoose'),
          onchange: (event: Event) => {
            const chosen = (event.currentTarget as HTMLInputElement).files?.[0];
            if (chosen === undefined) return;
            void toBase64(chosen).then((encoded) => {
              form.cover = encoded;
              m.redraw();
            });
          },
        }),
      ]),
      withCover === undefined
        ? undefined
        : [
            tickBox({
              className: 'fm-image-edit-check',
              checked: form.cover === null,
              onToggle: (remove) => {
                form.cover = remove ? null : undefined;
              },
              label: t('audioTags', 'coverRemove'),
            }),
            m(
              'button.btn-flat',
              { type: 'button', onclick: () => attrs.onExtractCover(withCover.location) },
              t('audioTags', 'coverExtract'),
            ),
          ],
    ]);
  }

  function patternPreview(all: readonly AudioTags[]): m.Children {
    if (form.pattern.trim() === '') return undefined;
    return m(
      'ul.fm-audio-pattern-preview',
      all.slice(0, 20).map((file) => {
        const parsed = parseFileName(form.pattern.trim(), fileName(file));
        const text =
          parsed === undefined
            ? t('audioTags', 'noMatch')
            : (Object.entries(parsed) as [AudioTagField, string | number][])
                .map(([name, value]) => `${t('audioTags', `f_${name}`)}: ${String(value)}`)
                .join(' · ');
        return m('li', { key: file.location.uri }, [m('strong', fileName(file)), ` — ${text}`]);
      }),
    );
  }

  function body(attrs: AudioTagsDialogAttrs): m.Children {
    if (failure !== undefined) return m('p', failure);
    const all = files;
    if (all === undefined) return m('p', t('audioTags', 'loading'));
    return m('.fm-audio-tags', [
      m('p', t('audioTags', 'files', all.length)),
      unreadable > 0
        ? m('p.fm-geo-hint', t('audioTags', 'unreadable', { n: unreadable }))
        : undefined,
      m(
        '.fm-audio-fields',
        TEXT_FIELDS.map((name) => field(all, name, false)),
        NUMBER_FIELDS.map((name) => field(all, name, true)),
      ),
      cover(all, attrs),
      m('label.fm-create-directory-field', [
        m('span', t('audioTags', 'pattern')),
        m('input.browser-default', {
          type: 'text',
          value: form.pattern,
          placeholder: t('audioTags', 'patternHint'),
          oninput: (event: Event) => {
            form.pattern = (event.currentTarget as HTMLInputElement).value;
          },
        }),
      ]),
      patternPreview(all),
      tickBox({
        className: 'fm-image-edit-check',
        checked: form.numberTracks,
        onToggle: (numberTracks) => {
          form.numberTracks = numberTracks;
        },
        label: t('audioTags', 'numberTracks'),
      }),
      tickBox({
        className: 'fm-image-edit-check',
        checked: form.backup,
        onToggle: (backup) => {
          form.backup = backup;
        },
        label: t('audioTags', 'backup'),
      }),
    ]);
  }

  return {
    view: ({ attrs }) => {
      if (attrs.request !== shown) open(attrs);
      const all = files ?? [];
      const edit = buildEdit(all, form.typed, {
        ...(form.cover === undefined ? {} : { cover: form.cover }),
        numberTracks: form.numberTracks,
        pattern: form.pattern,
      });
      const ready = all.length > 0 && hasChanges(edit);
      return m(LazyModalPanel, {
        title: t('audioTags', 'title'),
        className: 'fm-dense-modal',
        description: attrs.request === undefined ? undefined : body(attrs),
        isOpen: attrs.request !== undefined,
        closeOnEsc: true,
        onToggle: (isOpen: boolean) => {
          if (!isOpen) attrs.onCancel();
        },
        buttons: [
          { label: t('button', 'cancel'), onclick: attrs.onCancel },
          {
            label: t('audioTags', 'apply'),
            disabled: !ready,
            onclick: () => {
              if (ready) {
                attrs.onRun(
                  all.map((file) => file.location),
                  { ...edit, backupOriginal: form.backup },
                );
              }
            },
          },
        ],
      });
    },
  };
};
