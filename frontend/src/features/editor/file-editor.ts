import m, { type Component, type FactoryComponent } from 'mithril';
import { FlatButton, IconButton } from 'mithril-materialized';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { deviceFloppyIcon, sparklesIcon, textWrapIcon } from '../../components/tabler-icons';
import { labelWithBinding, tooltip } from '../../components/tooltip';
import { t } from '../../i18n';
import type { PaneId } from '../../models';
import { looksLikeGeoJson } from '../geo/geo-document';
import { GeoMapEditor, type GeoMapEditorAttrs } from '../geo-editor/geo-map-editor';
import { newTabButton } from '../panes/tab-strip';
import { COMMON_ENCODINGS, isDecodableLabel } from '../preview/text-encoding';
import type { EditorPreferences } from './editor-extensions';
import type { FileEditorController, FileEditorState } from './file-editor-controller';
import type { EditorLinkHandlers } from './link-actions';
import { markdownLinkClickHandler } from './markdown-links';

/** Links in the editor's preview browse in a pane, like links in the source; the editor stays. */
function previewLinkHandlers(
  links: EditorLinkHandlers | undefined,
): EditorLinkHandlers | undefined {
  if (links === undefined) return undefined;
  const { view: _view, ...browse } = links;
  return browse;
}

import { LinkAwareEditor } from './link-aware-editor';
import './file-editor.css';

export interface FileEditorAttrs {
  readonly state: FileEditorState;
  readonly controller: FileEditorController;
  readonly paneId?: PaneId;
  /** The editor settings; the defaults apply without them. */
  readonly preferences?: EditorPreferences;
  readonly onClose: () => void;
  /** Opens a new tab beside this one; the header shows it in place of the close button when set. */
  readonly onNewTab?: () => void;
  /** Actions for paths and URLs in the text (task 0271); absent where none are available. */
  readonly links?: EditorLinkHandlers;
  /** Client for the GeoJSON map editor (task 0278); the map toggle is hidden without it. */
  readonly mapClient?: GeoMapEditorAttrs['client'];
  /** Writes an exported copy of the GeoJSON next to the file (task 0281). */
  readonly onExportGeo?: GeoMapEditorAttrs['onExport'];
  /** Opens the file assistant in the other pane (task 0321); the button is hidden without it. */
  readonly onOpenAssistant?: () => void;
  /** Saves an image pasted or dropped into a Markdown file (task 0531). */
  readonly onImage?: (file: File) => Promise<string | undefined>;
  /** Shown under the text; a note's backlinks (task 0531). */
  readonly footer?: m.Children;
}

interface UnsavedChangesDialogAttrs {
  readonly open: boolean;
  readonly saving: boolean;
  readonly onSave: () => void;
  readonly onDiscard: () => void;
  readonly onCancel: () => void;
}

type CloseChoice = 'save' | 'discard' | 'cancel';

const UnsavedChangesDialog: FactoryComponent<UnsavedChangesDialogAttrs> = () => {
  let wasOpen = false;
  let keydownHandler: ((event: KeyboardEvent) => void) | undefined;

  const removeFocusTrap = () => {
    if (keydownHandler !== undefined) document.removeEventListener('keydown', keydownHandler);
    keydownHandler = undefined;
  };

  const updateFocusTrap = (dom: Element, open: boolean) => {
    removeFocusTrap();
    const dialog = dom.closest('[role="dialog"]');
    if (!open || dialog === null) {
      wasOpen = false;
      return;
    }
    const choices: readonly CloseChoice[] = ['save', 'discard', 'cancel'];
    const buttons = choices
      .map((choice) => dialog.querySelector<HTMLButtonElement>(`.fm-file-editor-close-${choice}`))
      .filter((button): button is HTMLButtonElement => button !== null && !button.disabled);
    if (!wasOpen) {
      buttons[0]?.focus();
    }
    wasOpen = true;
    keydownHandler = (event: KeyboardEvent) => {
      if (event.key !== 'Tab' || buttons.length === 0) return;
      const currentIndex = buttons.indexOf(document.activeElement as HTMLButtonElement);
      const nextIndex = event.shiftKey
        ? (currentIndex <= 0 ? buttons.length : currentIndex) - 1
        : (currentIndex + 1) % buttons.length;
      event.preventDefault();
      const next = buttons[nextIndex];
      next?.focus();
    };
    document.addEventListener('keydown', keydownHandler);
  };

  return {
    view: ({ attrs }) =>
      m(LazyModalPanel, {
        className: 'fm-file-editor-close-modal',
        title: t('editor', 'unsavedChanges'),
        description: m(
          'p',
          {
            oncreate: ({ dom }) => updateFocusTrap(dom, attrs.open),
            onupdate: ({ dom }) => updateFocusTrap(dom, attrs.open),
            onremove: removeFocusTrap,
          },
          t('editor', 'saveChangesBeforeClosing'),
        ),
        isOpen: attrs.open,
        showCloseButton: false,
        closeOnBackdropClick: false,
        closeOnEsc: true,
        onToggle: (open: boolean) => {
          if (!open) attrs.onCancel();
        },
        buttons: [
          {
            label: t('editor', 'yes'),
            className: 'fm-file-editor-close-choice fm-file-editor-close-save',
            disabled: attrs.saving,
            onclick: attrs.onSave,
          },
          {
            label: t('editor', 'no'),
            className: 'fm-file-editor-close-choice fm-file-editor-close-discard',
            onclick: attrs.onDiscard,
          },
          {
            label: t('editor', 'cancel'),
            className: 'fm-file-editor-close-choice fm-file-editor-close-cancel',
            onclick: attrs.onCancel,
          },
        ],
      }),
  };
};

export const FileEditor: Component<FileEditorAttrs> = {
  view: ({ attrs }) => {
    const { state, controller } = attrs;
    if (state.status === 'loading')
      return m('section.fm-file-editor', m('.fm-file-editor-message', t('editor', 'loading')));
    if (state.status === 'error')
      return m('section.fm-file-editor', [
        m('.fm-file-editor-message', state.message),
        m(FlatButton, { label: t('editor', 'close'), onclick: attrs.onClose }),
      ]);
    const requestClose = () => {
      if (controller.requestClose()) attrs.onClose();
    };
    const geoCapable =
      attrs.mapClient !== undefined &&
      state.language === 'json' &&
      (state.entry.name.toLowerCase().endsWith('.geojson') ||
        looksLikeGeoJson(state.content.slice(0, 4096)));
    return m(
      'section.fm-file-editor',
      {
        'aria-label': t('editor', 'editing', { name: state.entry.name }),
        'data-editor-pane-id': attrs.paneId,
        onkeydown: (event: KeyboardEvent) => {
          if (
            (event.metaKey || event.ctrlKey) &&
            !event.altKey &&
            !event.shiftKey &&
            event.key.toLowerCase() === 'w'
          ) {
            event.preventDefault();
            event.stopPropagation();
            requestClose();
          }
        },
      },
      [
        m('header.fm-file-editor-header', [
          m('strong', state.entry.name),
          state.dirty
            ? m('span.fm-file-editor-dirty', { title: t('editor', 'unsavedChanges') }, '●')
            : undefined,
          m('span.fm-file-editor-spacer'),
          geoCapable
            ? m(FlatButton, {
                label: state.mapMode === true ? t('geoEdit', 'textMode') : t('geoEdit', 'mapMode'),
                'aria-pressed': state.mapMode === true,
                onclick: () => controller.toggleMapMode(),
              })
            : undefined,
          state.language === 'json'
            ? m(FlatButton, {
                label: t('editor', 'formatJson'),
                onclick: () => controller.formatJson(),
              })
            : undefined,
          state.language === 'markdown'
            ? m(FlatButton, {
                label: state.previewVisible ? t('editor', 'edit') : t('editor', 'preview'),
                'aria-pressed': state.previewVisible,
                onclick: () => controller.togglePreview(),
              })
            : undefined,
          attrs.onOpenAssistant
            ? tooltip(
                t('editor', 'openAssistant'),
                m(
                  IconButton,
                  {
                    className: 'fm-file-editor-assistant',
                    'aria-label': t('editor', 'openAssistant'),
                    onclick: attrs.onOpenAssistant,
                  },
                  sparklesIcon({ size: 13 }),
                ),
              )
            : undefined,
          // The file's encoding, line ending and mark, with a way to convert it (task 0503).
          state.mapMode === true || state.encoding === undefined
            ? undefined
            : m('.fm-file-editor-encoding', [
                m('input.fm-file-editor-encoding-input', {
                  type: 'text',
                  list: 'fm-file-editor-encodings',
                  value: state.encoding,
                  disabled: state.dirty || state.saving,
                  title: t('editor', 'textEncoding'),
                  'aria-label': t('editor', 'textEncoding'),
                  onchange: (event: Event) => {
                    const input = event.target as HTMLInputElement;
                    const picked = input.value.trim().toLowerCase();
                    if (picked !== state.encoding && isDecodableLabel(picked)) {
                      void controller.setEncoding(picked);
                    } else {
                      input.value = state.encoding ?? '';
                    }
                  },
                }),
                m(
                  'datalist#fm-file-editor-encodings',
                  COMMON_ENCODINGS.map((label) => m('option', { value: label })),
                ),
                state.lineEnding === undefined
                  ? undefined
                  : m('span.fm-file-editor-line-ending', state.lineEnding.toUpperCase()),
                state.byteOrderMark === true ? m('span.fm-file-editor-bom', 'BOM') : undefined,
                state.encoding !== 'utf-8' || state.byteOrderMark === true
                  ? m(FlatButton, {
                      label: t('editor', 'saveAsUtf8'),
                      disabled: state.saving,
                      onclick: () => void controller.saveAsUtf8(),
                    })
                  : undefined,
              ]),
          // Wrapping only applies to the text view.
          state.mapMode === true || (state.language === 'markdown' && state.previewVisible)
            ? undefined
            : tooltip(
                t('editor', 'wrapLines'),
                m(
                  IconButton,
                  {
                    className: `fm-file-editor-icon-button${state.lineWrap === true ? ' is-on' : ''}`,
                    'aria-label': t('editor', 'wrapLines'),
                    'aria-pressed': String(state.lineWrap === true),
                    onclick: () => controller.toggleLineWrap(),
                  },
                  textWrapIcon({ size: 16 }),
                ),
              ),
          tooltip(
            labelWithBinding(state.saving ? t('editor', 'saving') : t('editor', 'save'), 'CTRL+S'),
            m(
              IconButton,
              {
                className: 'fm-file-editor-icon-button fm-file-editor-save',
                'aria-label': t('editor', 'save'),
                disabled: !state.dirty || state.saving,
                onclick: () => void controller.save(),
              },
              deviceFloppyIcon({ size: 16 }),
            ),
          ),
          // The editor is its own tab, which carries the close button, like every other tab.
          attrs.onNewTab === undefined ? undefined : newTabButton(attrs.onNewTab),
        ]),
        state.error ? m('.fm-file-editor-error', { role: 'alert' }, state.error) : undefined,
        state.large === true
          ? m('.fm-file-editor-warning', { role: 'status' }, t('editor', 'largeFileWarning'))
          : undefined,
        state.conflict
          ? m(
              '.fm-file-editor-conflict',
              { role: 'alertdialog', 'aria-label': t('editor', 'fileChangedOnDisk') },
              [
                m('span', t('editor', 'fileChangedMessage')),
                m(FlatButton, {
                  label: t('editor', 'reload'),
                  onclick: () => void controller.reload(),
                }),
                m(FlatButton, {
                  label: t('editor', 'overwrite'),
                  onclick: () => void controller.save(true),
                }),
                m(FlatButton, {
                  label: t('editor', 'saveAs'),
                  onclick: () => {
                    const uri = window.prompt(t('editor', 'saveAsPrompt'));
                    if (uri !== null && uri.trim() !== '') void controller.save(false, uri.trim());
                  },
                }),
                m(FlatButton, {
                  label: t('editor', 'cancel'),
                  onclick: () => controller.cancelClose(),
                }),
              ],
            )
          : undefined,
        m(
          '.fm-file-editor-content',
          state.mapMode === true && attrs.mapClient !== undefined
            ? m(GeoMapEditor, {
                client: attrs.mapClient,
                content: state.content,
                fileName: state.entry.name,
                ...(attrs.onExportGeo === undefined ? {} : { onExport: attrs.onExportGeo }),
                onChange: (content) => controller.setContent(content),
              })
            : state.language === 'markdown' && state.previewVisible
              ? m('.fm-file-editor-preview', {
                  innerHTML: state.previewHtml ?? '',
                  onclick: markdownLinkClickHandler(previewLinkHandlers(attrs.links), (url) =>
                    attrs.links?.openUrl(url),
                  ),
                })
              : m(LinkAwareEditor, {
                  content: state.content,
                  documentKey: state.entry.location.uri,
                  language: state.language,
                  // Re-linting megabytes after every pause stalls typing.
                  lint: state.large !== true,
                  ...(state.indentation === undefined ? {} : { indentation: state.indentation }),
                  ...(attrs.preferences === undefined ? {} : { preferences: attrs.preferences }),
                  onChange: (content) => controller.setContent(content),
                  onSave: () => void controller.save(),
                  onCursorChange: (offset) => controller.setCursor(offset),
                  ...(attrs.onImage === undefined || state.language !== 'markdown'
                    ? {}
                    : { onImage: attrs.onImage }),
                  lineWrapping: state.lineWrap === true,
                  ...(state.initialSelection === undefined
                    ? {}
                    : { selection: state.initialSelection }),
                  ...(attrs.links === undefined ? {} : { links: attrs.links }),
                }),
        ),
        attrs.footer,
        m(UnsavedChangesDialog, {
          open: state.closePending,
          saving: state.saving,
          onSave: () => {
            void controller.save().then((saved) => {
              if (saved) attrs.onClose();
            });
          },
          onDiscard: attrs.onClose,
          onCancel: () => controller.cancelClose(),
        }),
      ],
    );
  },
};
