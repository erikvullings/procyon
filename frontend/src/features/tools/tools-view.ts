/** The Toolbox tab: one tool at a time, chosen in the breadcrumb (task 0567). */
import m, { type FactoryComponent } from 'mithril';

import { technicalTextInputAttrs } from '../../a11y/technical-text-input';
import { t } from '../../i18n';
import { formatDateTime } from '../../i18n/format';
import { newTabButton } from '../panes/tab-strip';
import { pathFromUri } from '../workspace/workspace-layout';
import './tools.css';
import type { ClipboardContent } from './clipboard-content';
import {
  type Direction,
  type SaveResult,
  saveable,
  TOOL_IDS,
  type ToolId,
  type ToolInput,
  type ToolsController,
  toolOutput,
} from './tools-controller';
import { base64Encode } from './transforms';

export interface ToolsViewAttrs {
  readonly controller: ToolsController;
  readonly onNewTab?: () => void;
  /** Tells the person something happened (a copy, a save). */
  readonly notify: (message: string) => void;
}

const dataUrls = new WeakMap<Uint8Array, string>();

function dataUrl(mime: string, bytes: Uint8Array): string {
  const url = dataUrls.get(bytes) ?? `data:${mime};base64,${base64Encode(bytes)}`;
  dataUrls.set(bytes, url);
  return url;
}

function report(attrs: ToolsViewAttrs, result: SaveResult | undefined): void {
  if (result === undefined) return;
  if ('saved' in result) attrs.notify(t('tools', 'saved', { name: result.saved }));
  else if (result.problem === 'exists') attrs.notify(t('tools', 'nameExists'));
  else if (result.problem === 'noNotesFolder') attrs.notify(t('tools', 'noNotesFolder'));
  else attrs.notify(result.message ?? t('tools', 'saveFailed'));
}

function copyText(attrs: ToolsViewAttrs, text: string): void {
  const failed = () => attrs.notify(t('tools', 'copyFailed'));
  if (navigator.clipboard === undefined) failed();
  else
    void navigator.clipboard.writeText(text).then(() => attrs.notify(t('tools', 'copied')), failed);
}

const button = (label: string, onclick: () => void, extra: m.Attributes = {}): m.Children =>
  m('button.fm-tools-button', { type: 'button', onclick, ...extra }, label);

function choice<Value extends string>(
  options: ReadonlyArray<readonly [Value, string]>,
  selected: Value,
  onSelect: (value: Value) => void,
): m.Children {
  return m(
    '.fm-tools-choice',
    { role: 'group' },
    options.map(([value, label]) =>
      button(label, () => onSelect(value), {
        'aria-pressed': value === selected ? 'true' : 'false',
      }),
    ),
  );
}

function saveRow(attrs: ToolsViewAttrs): m.Children {
  const { controller } = attrs;
  const content = saveable(controller.state);
  if (content === undefined) return undefined;
  return m('.fm-tools-save', [
    m('input.fm-tools-file-name', {
      ...technicalTextInputAttrs,
      'aria-label': t('tools', 'fileName'),
      placeholder: content.suggestedName,
      value: controller.state.fileName,
      oninput: (event: InputEvent) =>
        void controller.update({ fileName: (event.target as HTMLInputElement).value }),
    }),
    button(t('tools', 'saveFile'), () => {
      void controller.save().then((result) => report(attrs, result));
    }),
    m('span.fm-tools-folder', t('tools', 'folder', { path: pathFromUri(controller.folder.uri) })),
  ]);
}

function pasteArea(attrs: ToolsViewAttrs): m.Children {
  return m('input.fm-tools-paste', {
    'aria-label': t('tools', 'pasteHint'),
    placeholder: t('tools', 'pasteHint'),
    value: '',
    onpaste: (event: ClipboardEvent) => {
      event.preventDefault();
      if (event.clipboardData !== null) void attrs.controller.paste(event.clipboardData);
    },
  });
}

function clipboardTool(attrs: ToolsViewAttrs): m.Children {
  const { controller } = attrs;
  const { clipboard, clipboardRefused } = controller.state;
  return [
    m('.fm-tools-row', [
      button(t('tools', 'paste'), () => void controller.readClipboard()),
      pasteArea(attrs),
    ]),
    clipboardRefused ? m('p.fm-tools-error', { role: 'alert' }, t('tools', 'refused')) : undefined,
    clipboard === undefined
      ? m('p.fm-tools-hint', t('tools', 'empty'))
      : clipboard.kind === 'text'
        ? m('textarea.fm-tools-text', {
            ...technicalTextInputAttrs,
            'aria-label': t('tools', 'clipboard'),
            value: clipboard.text,
            oninput: (event: InputEvent) =>
              void controller.update({
                clipboard: { kind: 'text', text: (event.target as HTMLTextAreaElement).value },
              }),
          })
        : clipboard.kind === 'image'
          ? m('img.fm-tools-image', {
              src: dataUrl(clipboard.mime, clipboard.bytes),
              alt: t('tools', 'clipboard'),
            })
          : [
              m('p.fm-tools-hint', t('tools', 'filesReadOnly')),
              m(
                'ul.fm-tools-files',
                clipboard.names.map((name) =>
                  m('li', name.includes('://') ? pathFromUri(name) : name),
                ),
              ),
            ],
    clipboard === undefined || clipboard.kind === 'files'
      ? undefined
      : m('.fm-tools-row', [
          clipboard.kind === 'text'
            ? button(t('tools', 'copy'), () => copyText(attrs, clipboard.text))
            : undefined,
          button(t('tools', 'saveNote'), () => {
            void controller.saveNote().then((result) => report(attrs, result));
          }),
        ]),
    saveRow(attrs),
    m(ClipboardHistory, attrs),
  ];
}

function preview(content: ClipboardContent): string {
  if (content.kind === 'image') return t('tools', 'picture');
  if (content.kind === 'files')
    return content.names.map((name) => name.split(/[/\\]/u).pop()).join(', ');
  return content.text.slice(0, 120);
}

function historyList(attrs: ToolsViewAttrs): m.Children {
  const { controller } = attrs;
  const { history, clipboard } = controller.state;
  if (history.length === 0) return undefined;
  return [
    m('.fm-tools-row', [
      m('h3', t('tools', 'history')),
      button(t('tools', 'clearHistory'), () => void controller.clearHistory()),
    ]),
    m(
      'ul.fm-tools-history',
      history.map((entry) =>
        m(
          'li',
          { key: entry.id },
          m(
            'button',
            {
              type: 'button',
              'aria-current': entry.content === clipboard ? 'true' : undefined,
              onclick: () => void controller.showEntry(entry),
            },
            [
              m('span', preview(entry.content)),
              m('time', formatDateTime(new Date(entry.capturedAt))),
            ],
          ),
        ),
      ),
    ),
  ];
}

/** How often a visible clipboard tool asks the host what was copied. */
const HISTORY_INTERVAL_MS = 5000;

const ClipboardHistory: FactoryComponent<ToolsViewAttrs> = ({ attrs }) => {
  // Mithril may reuse the component for another tab's controller.
  let { controller } = attrs;
  const timer = setInterval(() => void controller.refreshHistory(), HISTORY_INTERVAL_MS);
  return {
    onremove: () => clearInterval(timer),
    view: ({ attrs }) => {
      controller = attrs.controller;
      return m('.fm-tools-history-panel', historyList(attrs));
    },
  };
};

function inputArea(attrs: ToolsViewAttrs, input: ToolInput): m.Children {
  const { controller } = attrs;
  return [
    m('.fm-tools-row', [
      m('h3', t('tools', 'input')),
      button(t('tools', 'useClipboard'), () => void controller.inputFromClipboard()),
      m('label.fm-tools-button', [
        t('tools', 'openFile'),
        m('input.fm-tools-open', {
          type: 'file',
          onchange: (event: Event) => {
            const target = event.target as HTMLInputElement;
            const file = target.files?.[0];
            target.value = '';
            if (file === undefined) return;
            void controller.loadFile(file).then((taken) => {
              if (!taken) attrs.notify(t('tools', 'tooLarge'));
            });
          },
        }),
      ]),
    ]),
    controller.state.clipboardRefused
      ? m('p.fm-tools-error', { role: 'alert' }, t('tools', 'refused'))
      : undefined,
    input.kind === 'file'
      ? m('.fm-tools-row', [
          m('span.fm-tools-hint', `${input.name} (${input.bytes.length})`),
          button(
            t('tools', 'removeFile'),
            () => void controller.update({ input: { kind: 'text', text: '' } }),
          ),
        ])
      : m('textarea.fm-tools-text', {
          ...technicalTextInputAttrs,
          'aria-label': t('tools', 'input'),
          ...(controller.state.tool === 'timestamp'
            ? { placeholder: t('tools', 'timestampHint') }
            : {}),
          value: input.text,
          oninput: (event: InputEvent) =>
            void controller.update({
              input: { kind: 'text', text: (event.target as HTMLTextAreaElement).value },
            }),
        }),
  ];
}

function outputArea(attrs: ToolsViewAttrs): m.Children {
  const output = toolOutput(attrs.controller.state);
  if (output === undefined) return undefined;
  if (output.kind === 'invalid')
    return m('p.fm-tools-error', { role: 'alert' }, t('tools', 'invalid'));
  return [
    m('.fm-tools-row', [
      m('h3', t('tools', 'output')),
      output.kind === 'text'
        ? button(t('tools', 'copy'), () => copyText(attrs, output.text))
        : undefined,
    ]),
    output.kind === 'text'
      ? m('textarea.fm-tools-text', {
          readonly: true,
          'aria-label': t('tools', 'output'),
          value: output.text,
        })
      : output.kind === 'image'
        ? m('img.fm-tools-image', {
            src: dataUrl(output.mime, output.bytes),
            alt: t('tools', 'output'),
          })
        : m('p.fm-tools-hint', t('tools', 'binary', { size: output.bytes.length })),
    saveRow(attrs),
  ];
}

const PASSWORD_CLASSES = [
  ['lowercase', 'a–z'],
  ['uppercase', 'A–Z'],
  ['digits', '0–9'],
  ['symbols', '#$%'],
] as const;

function checkbox(label: string, checked: boolean, onchange: (checked: boolean) => void) {
  return m('label.fm-tools-check', [
    m('input', {
      type: 'checkbox',
      checked,
      onchange: (event: Event) => onchange((event.target as HTMLInputElement).checked),
    }),
    m('span', label),
  ]);
}

function passwordTool(attrs: ToolsViewAttrs): m.Children {
  const { controller } = attrs;
  const { password, passwordOptions, passwordError } = controller.state;
  return [
    m('.fm-tools-row', [
      m('input.fm-tools-password', {
        ...technicalTextInputAttrs,
        readonly: true,
        'aria-label': t('tools', 'password'),
        value: password,
      }),
      button(t('tools', 'copy'), () => {
        void controller
          .copyPassword()
          .then((done) => attrs.notify(t('tools', done ? 'passwordCopied' : 'copyFailed')));
      }),
      button(t('tools', 'regenerate'), () => void controller.newPassword()),
    ]),
    passwordError === undefined
      ? undefined
      : m('p.fm-tools-error', { role: 'alert' }, passwordError),
    m('.fm-tools-row', [
      m('label', [
        t('tools', 'length'),
        ' ',
        m('input.fm-tools-length', {
          type: 'number',
          min: 4,
          max: 256,
          value: passwordOptions.length,
          onchange: (event: Event) => {
            const length = Number((event.target as HTMLInputElement).value);
            if (Number.isInteger(length) && length > 0)
              void controller.setPasswordOptions({ length });
          },
        }),
      ]),
      PASSWORD_CLASSES.map(([key, label]) =>
        checkbox(label, passwordOptions[key], (checked) => {
          void controller.setPasswordOptions({ [key]: checked });
        }),
      ),
      checkbox(t('tools', 'lookAlikes'), passwordOptions.avoidLookAlikes === true, (checked) => {
        void controller.setPasswordOptions({ avoidLookAlikes: checked });
      }),
    ]),
  ];
}

function transformTool(attrs: ToolsViewAttrs): m.Children {
  const { controller } = attrs;
  const { tool, direction, jsonMode, input, hashes } = controller.state;
  if (tool === 'password') return passwordTool(attrs);
  if (tool === 'uuid')
    return [
      m('.fm-tools-row', [button(t('tools', 'newUuid'), () => void controller.newUuid())]),
      outputArea(attrs),
    ];
  return [
    tool === 'base64' || tool === 'url'
      ? choice<Direction>(
          [
            ['encode', t('tools', 'encode')],
            ['decode', t('tools', 'decode')],
          ],
          direction,
          (value) => void controller.update({ direction: value }),
        )
      : undefined,
    tool === 'json'
      ? choice(
          [
            ['format', t('tools', 'format')],
            ['minify', t('tools', 'minify')],
          ],
          jsonMode,
          (value) => void controller.update({ jsonMode: value }),
        )
      : undefined,
    inputArea(attrs, input),
    tool === 'hash' && controller.state.hashesUnavailable
      ? m('p.fm-tools-error', { role: 'alert' }, t('tools', 'hashUnavailable'))
      : undefined,
    tool === 'hash'
      ? m(
          'dl.fm-tools-hashes',
          hashes.map((hash) => [
            m('dt', hash.algorithm),
            m('dd', [
              m('code', hash.value),
              button(t('tools', 'copy'), () => copyText(attrs, hash.value)),
            ]),
          ]),
        )
      : outputArea(attrs),
  ];
}

export const ToolsView: FactoryComponent<ToolsViewAttrs> = () => ({
  view: ({ attrs }) => {
    const { controller } = attrs;
    const selected = controller.state.tool;
    return m('.fm-tools', [
      m('.fm-tools-header', [
        m(
          // Not a `nav`: Materialize styles that as its top bar.
          '.fm-tools-breadcrumb',
          { role: 'navigation', 'aria-label': t('tools', 'tabTitle') },
          [
            m('h2', t('tools', 'tabTitle')),
            m('span', { 'aria-hidden': 'true' }, '/'),
            m(
              // Materialize hides a `select` without this class.
              'select.browser-default.fm-tools-picker',
              {
                'aria-label': t('tools', 'tool'),
                value: selected,
                onchange: (event: Event) =>
                  void controller.select((event.target as HTMLSelectElement).value as ToolId),
              },
              TOOL_IDS.map((tool) => m('option', { value: tool }, t('tools', tool))),
            ),
          ],
        ),
        attrs.onNewTab === undefined ? undefined : newTabButton(attrs.onNewTab),
      ]),
      m('.fm-tools-detail', selected === 'clipboard' ? clipboardTool(attrs) : transformTool(attrs)),
    ]);
  },
});
