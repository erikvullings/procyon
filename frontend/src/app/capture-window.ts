/**
 * The desktop quick capture window (task 0531): one line, Enter appends it to the inbox or today's
 * note and closes the window; Escape closes it.
 */
import m, { type FactoryComponent } from 'mithril';
import type { FileManagerClient } from '../api/client/file-manager-client';
import { localDate } from '../features/notes/notes-state';
import '../features/notes/notes.css';
import { errorText, t } from '../i18n';
import { applyAppearance } from './viewer-window';

export interface CaptureWindowAttrs {
  readonly client: Pick<FileManagerClient, 'captureNote' | 'closeQuickCapture' | 'getSettings'>;
}

export function isCaptureWindow(search: string): boolean {
  return new URLSearchParams(search).has('capture');
}

export const CaptureWindow: FactoryComponent<CaptureWindowAttrs> = ({ attrs: initial }) => {
  // The client is fixed for the window's lifetime.
  const { client } = initial;
  let text = '';
  let busy = false;
  let error: string | undefined;

  const close = () => void client.closeQuickCapture().catch(() => globalThis.close());

  async function save(): Promise<void> {
    if (busy || text.trim() === '') return;
    busy = true;
    error = undefined;
    try {
      await client.captureNote(text, localDate());
      text = '';
      close();
    } catch (failure) {
      error = errorText(failure);
    }
    busy = false;
    m.redraw();
  }

  return {
    oninit: () => {
      client.getSettings().then(
        (settings) => {
          applyAppearance(settings);
          m.redraw();
        },
        () => undefined,
      );
    },
    view: () =>
      m('.fm-capture-window', [
        m('label', { for: 'fm-capture-line' }, t('notes', 'captureTitle')),
        m('input#fm-capture-line.browser-default', {
          type: 'text',
          value: text,
          placeholder: t('notes', 'captureLabel'),
          readonly: busy,
          oncreate: ({ dom }) => (dom as HTMLInputElement).focus(),
          oninput: (event: Event) => {
            text = (event.target as HTMLInputElement).value;
            error = undefined;
          },
          onkeydown: (event: KeyboardEvent) => {
            if (event.key === 'Escape') close();
            else if (event.key === 'Enter' && !event.isComposing) {
              event.preventDefault();
              void save();
            }
          },
        }),
        error === undefined ? undefined : m('.fm-field-error', { role: 'alert' }, error),
      ]),
  };
};
