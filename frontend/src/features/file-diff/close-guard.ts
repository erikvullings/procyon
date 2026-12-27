/** Holds back whatever would discard unsaved edits until the person has decided. */
import m from 'mithril';
import { t } from '../../i18n';
import type { EditSession } from './edit-session';

export interface CloseGuard {
  /** Runs `proceed` now, or after the person agrees. */
  guarded(proceed: () => void): void;
  prompt(): m.Children;
  reset(): void;
}

export function createCloseGuard(session: () => EditSession | undefined): CloseGuard {
  let pending: (() => void) | undefined;
  const button = (className: string, label: string, onclick: () => void) =>
    m(`button.${className}`, { type: 'button', onclick }, label);

  return {
    guarded: (proceed) => {
      if (session()?.dirty === true) pending = proceed;
      else proceed();
    },
    reset: () => {
      pending = undefined;
    },
    prompt: () => {
      const proceed = pending;
      if (proceed === undefined) return undefined;
      return m('.fm-diff-guard', { role: 'alertdialog', 'aria-label': t('fileDiff', 'unsaved') }, [
        m('strong', t('fileDiff', 'unsaved')),
        button('fm-diff-guard-save', t('fileDiff', 'saveAndContinue'), () => {
          void session()
            ?.saveAll()
            .then((saved) => {
              pending = undefined;
              // A conflict or error stays visible beside its file.
              if (saved) proceed();
              m.redraw();
            });
        }),
        button('fm-diff-guard-discard', t('fileDiff', 'discard'), () => {
          pending = undefined;
          proceed();
        }),
        button('fm-diff-guard-cancel', t('fileDiff', 'keepEditing'), () => {
          pending = undefined;
        }),
      ]);
    },
  };
}
