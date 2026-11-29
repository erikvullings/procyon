import m, { type FactoryComponent } from 'mithril';
import { FlatButton } from 'mithril-materialized';
import { inlineEditActions } from '../../components/inline-edit-actions';

import { operationEntryErrorText, t } from '../../i18n';
import {
  type ChecksumAlgorithm,
  type ChecksumEntry,
  checksumAlgorithmLabel,
  type Location,
  type VerificationReport,
  type VerificationStatus,
} from '../../models';
import { findDigestMatches } from './checksum-state';

export interface ChecksumResultsViewAttrs {
  readonly algorithms: readonly ChecksumAlgorithm[];
  readonly entries: readonly ChecksumEntry[];
  readonly totalEntries: number;
  readonly isComplete: boolean;
  readonly isCancelled: boolean;
  readonly verification?: VerificationReport;
  /** Where the results were last written, shown as a confirmation hint. */
  readonly savedTo?: Location;
  readonly error?: string;
  readonly onCopy: (algorithm: ChecksumAlgorithm) => void;
  /** Writes the results to `fileName` in the active pane's directory. */
  readonly onSave: (algorithm: ChecksumAlgorithm, fileName: string) => void;
  /** Default filename offered when the save form opens. */
  readonly suggestedFileName: (algorithm: ChecksumAlgorithm) => string;
  readonly onVerify: (content: string) => void;
  readonly onCancel: () => void;
  readonly hasJob: boolean;
  /** Whether the modal opens by itself when a calculation finishes. */
  readonly autoOpen: boolean;
  readonly onAutoOpenChange: (value: boolean) => void;
}

function verificationLabel(status: VerificationStatus): string {
  switch (status) {
    case 'match':
      return t('checksums', 'verificationMatch');
    case 'mismatch':
      return t('checksums', 'verificationMismatch');
    case 'missing':
      return t('checksums', 'verificationMissing');
  }
}

export function progressLabel(attrs: ChecksumResultsViewAttrs): string {
  if (attrs.isCancelled)
    return t('checksums', 'cancelledAfter', {
      count: attrs.entries.length,
      total: attrs.totalEntries,
    });
  if (attrs.isComplete)
    return t('checksums', 'hashedOfTotal', {
      count: attrs.entries.length,
      total: attrs.totalEntries,
    });
  return t('checksums', 'hashingOfTotal', {
    count: attrs.entries.length,
    total: attrs.totalEntries,
  });
}

/** A checksum-file line is `<digest>  <path>`; `#` lines and blanks are comments. */
const CHECKSUM_FILE_LINE = /^\s*[0-9a-fA-F]{8,}\s+\S/;

/** Returns a problem description when `text` is not checksum-file content, else undefined. */
function verifyProblem(text: string): string | undefined {
  const lines = text
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line !== '' && !line.startsWith('#'));
  if (lines.length === 0) return t('checksums', 'notChecksumFile');
  return lines.every((line) => CHECKSUM_FILE_LINE.test(line))
    ? undefined
    : t('checksums', 'notChecksumFile');
}

function comparisonResult(attrs: ChecksumResultsViewAttrs, pasted: string): m.Children {
  const matches = findDigestMatches(attrs.entries, attrs.algorithms, pasted);
  return matches.length === 0
    ? m('p.checksum-results__compare--none', t('checksums', 'digestNoMatch'))
    : m(
        'ul',
        matches.map((match) =>
          m(
            'li.checksum-results__compare--match',
            { key: `${match.relativePath}:${match.algorithm}` },
            t('checksums', 'digestMatchLine', {
              path: match.relativePath,
              algorithm: checksumAlgorithmLabel(match.algorithm),
            }),
          ),
        ),
      );
}

/**
 * Presents a checksum job's per-entry results with copy, save-to-file and
 * verify-against-file affordances (spec §18, task 0077).
 *
 * Saving and verifying deliberately go through the caller: this view only
 * asks for the rendered text, so file writing stays on the one audited path
 * (spec §35).
 */
export const ChecksumResultsView: FactoryComponent<ChecksumResultsViewAttrs> = () => {
  let selectedAlgorithm: ChecksumAlgorithm | undefined;
  let verifyText = '';
  let verifyError: string | undefined;
  let pastedDigest = '';
  // The save form is inline rather than a native dialog: saving goes through
  // the backend's provider WRITE path, so the destination is a name inside the
  // pane's current directory, not an arbitrary OS path (task 0077).
  let saveOpen = false;
  let saveFileName = '';

  return {
    view: ({ attrs }) => {
      const algorithm = selectedAlgorithm ?? attrs.algorithms[0];
      const hasEntries = algorithm !== undefined && attrs.entries.length > 0;
      return m('section.checksum-results', { 'aria-label': t('checksums', 'ariaLabel') }, [
        attrs.hasJob && m('p.checksum-results__progress', progressLabel(attrs)),

        attrs.error !== undefined &&
          m('p.checksum-results__error', { role: 'alert' }, [
            m('strong', t('checksums', 'errorLabel')),
            ` ${attrs.error}`,
          ]),

        attrs.algorithms.length > 1 &&
          m('label.checksum-results__algorithm', [
            t('checksums', 'algorithmLabel'),
            m(
              'select.browser-default',
              {
                value: algorithm,
                onchange: (event: Event) => {
                  selectedAlgorithm = (event.target as HTMLSelectElement)
                    .value as ChecksumAlgorithm;
                },
              },
              attrs.algorithms.map((option) =>
                m('option', { value: option }, checksumAlgorithmLabel(option)),
              ),
            ),
          ]),

        m('div.checksum-results__actions', [
          m(
            FlatButton,
            {
              className: 'checksum-results__action',
              disabled: !hasEntries,
              onclick: () => algorithm !== undefined && attrs.onCopy(algorithm),
            },
            t('checksums', 'copy'),
          ),
          m(
            FlatButton,
            {
              className: 'checksum-results__action checksum-results__save-open',
              disabled: !hasEntries,
              onclick: () => {
                if (algorithm === undefined) return;
                saveFileName = attrs.suggestedFileName(algorithm);
                saveOpen = true;
              },
            },
            t('checksums', 'saveFile'),
          ),
        ]),

        saveOpen &&
          algorithm !== undefined &&
          m(
            'form.checksum-results__save',
            {
              onsubmit: (event: Event) => {
                event.preventDefault();
                attrs.onSave(algorithm, saveFileName);
                saveOpen = false;
              },
            },
            [
              m('label', [
                t('checksums', 'saveAsInCurrentDirectory'),
                m('input.checksum-results__save-name', {
                  type: 'text',
                  value: saveFileName,
                  oninput: (event: Event) => {
                    saveFileName = (event.target as HTMLInputElement).value;
                  },
                }),
              ]),
              ...inlineEditActions({
                confirmClass: 'checksum-results__save-confirm',
                cancelClass: 'checksum-results__save-cancel',
                confirmDisabled: saveFileName.trim() === '',
                onCancel: () => {
                  saveOpen = false;
                },
              }),
            ],
          ),

        attrs.savedTo !== undefined &&
          m(
            'p.checksum-results__saved',
            { role: 'status' },
            t('checksums', 'savedTo', { location: decodeURIComponent(attrs.savedTo.uri) }),
          ),

        m(
          'div.checksum-results__table-wrap',
          m('table.checksum-results__table', [
            m(
              'thead',
              m('tr', [
                m('th', t('checksums', 'columnFile')),
                m('th', t('checksums', 'columnSize')),
                m('th', t('checksums', 'columnDigest')),
              ]),
            ),
            m(
              'tbody',
              attrs.entries.map((entry) =>
                m('tr', { key: entry.location.uri }, [
                  m('td', entry.relativePath),
                  m('td', t('checksums', 'sizeBytes', { size: entry.size })),
                  m(
                    'td.checksum-results__digest',
                    entry.error != null
                      ? m(
                          'span.checksum-results__entry-error',
                          operationEntryErrorText({ code: entry.errorCode, message: entry.error }),
                        )
                      : m(
                          'code',
                          algorithm === undefined ? '' : (entry.checksums[algorithm] ?? '—'),
                        ),
                  ),
                ]),
              ),
            ),
          ]),
        ),

        m('div.checksum-results__section', [
          m('h3.checksum-results__heading', t('checksums', 'compareWithDigest')),
          m('input.checksum-results__digest-input', {
            type: 'text',
            spellcheck: false,
            'aria-label': t('checksums', 'digestToCompare'),
            placeholder: t('checksums', 'digestPlaceholder'),
            value: pastedDigest,
            oninput: (event: Event) => {
              pastedDigest = (event.target as HTMLInputElement).value;
            },
          }),
          pastedDigest.trim() !== '' &&
            attrs.entries.length > 0 &&
            m(
              'div.checksum-results__compare-result',
              { role: 'status' },
              comparisonResult(attrs, pastedDigest),
            ),
        ]),

        m('div.checksum-results__section', [
          m('h3.checksum-results__heading', t('checksums', 'verifyAgainstFile')),
          m('textarea.checksum-results__verify-input', {
            'aria-label': t('checksums', 'checksumFileContents'),
            'aria-invalid': verifyError === undefined ? undefined : 'true',
            rows: 4,
            placeholder: t('checksums', 'verifyPlaceholder'),
            value: verifyText,
            oninput: (event: Event) => {
              verifyText = (event.target as HTMLTextAreaElement).value;
              verifyError = undefined;
            },
          }),
          verifyError !== undefined &&
            m('p.checksum-results__field-error', { role: 'alert' }, [
              m('strong', t('checksums', 'errorLabel')),
              ` ${verifyError}`,
            ]),
          m(
            FlatButton,
            {
              className: 'checksum-results__action checksum-results__verify-button',
              disabled: verifyText.trim() === '',
              onclick: () => {
                verifyError = verifyProblem(verifyText);
                if (verifyError === undefined) attrs.onVerify(verifyText);
              },
            },
            t('checksums', 'verify'),
          ),
          attrs.verification !== undefined &&
            m('div.checksum-results__verification', [
              m(
                'p.checksum-results__verification-summary',
                t('checksums', 'verificationSummary', {
                  matched: attrs.verification.matched,
                  mismatched: attrs.verification.mismatched,
                  missing: attrs.verification.missing,
                }),
              ),
              m(
                'ul',
                attrs.verification.results.map((result) =>
                  m(
                    'li',
                    {
                      key: result.path,
                      class: `checksum-results__verification--${result.status}`,
                    },
                    t('checksums', 'verificationResultLine', {
                      path: result.path,
                      label: verificationLabel(result.status),
                    }),
                  ),
                ),
              ),
            ]),
        ]),

        // Only relevant while a job runs; once results are in there is nothing to wait for.
        !attrs.isComplete &&
          m('label.checksum-results__auto-open', [
            m('input[type=checkbox]', {
              checked: attrs.autoOpen,
              onchange: (event: Event) =>
                attrs.onAutoOpenChange((event.currentTarget as HTMLInputElement).checked),
            }),
            m('span', t('checksums', 'autoOpen')),
          ]),
      ]);
    },
  };
};
