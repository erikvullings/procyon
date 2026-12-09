import { errorText, t } from '../../i18n';

/** What `/remember` needs from the owner: store a lesson written in the person's own words. */
export type TerminalRemember = (words: string) => Promise<void>;

/** The text of `/remember <words>`, and whether it is a notice rather than information. */
export async function rememberOutput(
  remember: TerminalRemember | undefined,
  argument: string,
): Promise<{ readonly lines: string[]; readonly notice: boolean }> {
  if (remember === undefined) {
    return { lines: [t('terminal', 'slashUnsupported')], notice: true };
  }
  const words = argument.trim();
  if (words === '') return { lines: [t('agentLessons', 'rememberUsage')], notice: true };
  try {
    await remember(words);
  } catch (error) {
    return { lines: [errorText(error)], notice: true };
  }
  return { lines: [t('agentLessons', 'remembered')], notice: false };
}
