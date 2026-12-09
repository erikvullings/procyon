import m, { type FactoryComponent } from 'mithril';
import { errorText, t } from '../../i18n';

export interface RememberLessonFormAttrs {
  /** Stores the lesson; only the person's words, and the tool they name, are sent. */
  readonly onSubmit: (words: string, tool?: string) => Promise<void>;
  readonly onClose: () => void;
}

/**
 * "Remember this" on an answer (task 0410): the person writes the lesson or correction in their
 * own words, and may name the tool it is about. The answer's text is never part of it.
 */
export const RememberLessonForm: FactoryComponent<RememberLessonFormAttrs> = () => {
  let words = '';
  let tool = '';
  let busy = false;
  let error: string | undefined;

  const submit = async (attrs: RememberLessonFormAttrs): Promise<void> => {
    const trimmed = words.trim();
    if (trimmed === '' || busy) return;
    busy = true;
    error = undefined;
    try {
      const named = tool.trim();
      await attrs.onSubmit(trimmed, named === '' ? undefined : named);
      attrs.onClose();
    } catch (failure) {
      error = errorText(failure);
    }
    busy = false;
    m.redraw();
  };

  return {
    view: ({ attrs }) =>
      m(
        'form.fm-chat-remember',
        {
          'aria-label': t('agentLessons', 'rememberTitle'),
          onsubmit: (event: Event) => {
            event.preventDefault();
            void submit(attrs);
          },
        },
        [
          m('p.helper-text', t('agentLessons', 'rememberHint')),
          m('textarea.browser-default.fm-chat-remember-words', {
            rows: 3,
            value: words,
            placeholder: t('agentLessons', 'rememberPlaceholder'),
            'aria-label': t('agentLessons', 'rememberWords'),
            oninput: (event: InputEvent) => {
              words = (event.currentTarget as HTMLTextAreaElement).value;
            },
          }),
          m('label.fm-mcp-field', [
            m('span', t('agentLessons', 'rememberTool')),
            m('input.fm-chat-remember-tool[type=text]', {
              value: tool,
              placeholder: 'edit_file',
              autocomplete: 'off',
              spellcheck: false,
              oninput: (event: InputEvent) => {
                tool = (event.currentTarget as HTMLInputElement).value;
              },
            }),
          ]),
          error === undefined ? undefined : m('p.fm-lessons-error', { role: 'alert' }, error),
          m('.fm-chat-remember-actions', [
            m(
              'button.btn-flat.fm-chat-remember-save',
              {
                type: 'submit',
                disabled: busy || words.trim() === '',
              },
              t('agentLessons', 'rememberSave'),
            ),
            m(
              'button.btn-flat.fm-chat-remember-cancel',
              { type: 'button', onclick: () => attrs.onClose() },
              t('agentLessons', 'cancel'),
            ),
          ]),
        ],
      ),
  };
};
