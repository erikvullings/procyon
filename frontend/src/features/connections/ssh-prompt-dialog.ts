import m, { type FactoryComponent } from 'mithril';
import { PasswordInput, TextInput } from 'mithril-materialized';
import { technicalTextInputAttrs } from '../../a11y/technical-text-input';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { t } from '../../i18n';
import type { SshPromptRequest } from '../../models/connection';

/**
 * Asks the questions an SSH server puts while logging in (keyboard-interactive, task 0505): a
 * password, a one-time code. A question whose `echo` is false is hidden while typing. Answers go
 * back once; nothing is kept here after the dialog closes.
 */
export interface SshPromptDialogAttrs {
  readonly request: SshPromptRequest | undefined;
  /** Name of the connection being logged in to, shown so the person knows which server asks. */
  readonly connectionName?: string | undefined;
  readonly onAnswer: (answers: readonly string[]) => void;
  readonly onCancel: () => void;
}

export const SshPromptDialog: FactoryComponent<SshPromptDialogAttrs> = () => {
  let shownFor: string | undefined;
  let answers: string[] = [];
  return {
    view: ({ attrs }) => {
      const { request } = attrs;
      if (request?.promptId !== shownFor) {
        shownFor = request?.promptId;
        answers = request === undefined ? [] : request.prompts.map(() => '');
      }
      const submit = (): void => attrs.onAnswer(answers);
      return m(LazyModalPanel, {
        title: attrs.connectionName ?? t('connections', 'sshPromptTitle'),
        description:
          request === undefined
            ? undefined
            : [
                request.name.length > 0 ? m('p.fm-ssh-prompt-name', request.name) : undefined,
                request.instructions.length > 0
                  ? m('p.fm-ssh-prompt-instructions', request.instructions)
                  : undefined,
                ...request.prompts.map((prompt, index) =>
                  m(prompt.echo ? TextInput : PasswordInput, {
                    label: prompt.text.trim().replace(/:\s*$/, ''),
                    value: answers[index] ?? '',
                    oninput: (value: string) => {
                      answers[index] = value;
                    },
                    onkeydown: (event: KeyboardEvent) => {
                      if (event.key === 'Enter') submit();
                    },
                    ...technicalTextInputAttrs,
                  }),
                ),
              ],
        isOpen: request !== undefined,
        closeOnEsc: true,
        onToggle: (open: boolean) => {
          if (!open) attrs.onCancel();
        },
        buttons: [
          { label: t('button', 'cancel'), onclick: attrs.onCancel },
          { label: t('connections', 'sshPromptContinue'), onclick: submit },
        ],
      });
    },
  };
};
