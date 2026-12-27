/** Virtualised hex comparison: 16 bytes of each file per row, differing bytes marked. */
import m, { type FactoryComponent } from 'mithril';
import { t } from '../../i18n';
import { BYTES_PER_ROW, type HexDiffSession } from './hex-diff-session';
import type { Side } from './line-diff';
import { VirtualRows } from './virtual-rows';

const ROW_HEIGHT = 20;

const hex = (byte: number) => byte.toString(16).padStart(2, '0');
const printable = (byte: number) => (byte >= 0x20 && byte < 0x7f ? String.fromCharCode(byte) : '.');

function cells(session: HexDiffSession, side: Side, offset: number): m.Children {
  const other: Side = side === 'left' ? 'right' : 'left';
  const bytes: m.Children[] = [];
  const text: m.Children[] = [];
  for (let at = offset; at < offset + BYTES_PER_ROW; at++) {
    const byte = session.sources[side].byte(at);
    // A byte only one file has differs too.
    const differs = byte !== undefined && byte !== session.sources[other].byte(at);
    const tag = differs ? `mark.fm-diff-mark.fm-diff-mark-${side}` : 'span';
    bytes.push(m(tag, byte === undefined ? '  ' : hex(byte)), ' ');
    text.push(m(tag, byte === undefined ? ' ' : printable(byte)));
  }
  return [m('span.fm-hex-bytes', bytes), m('span.fm-hex-ascii', text)];
}

function hexRow(session: HexDiffSession, index: number): m.Vnode {
  const offset = index * BYTES_PER_ROW;
  const difference = session.difference();
  const current = difference !== undefined && Math.floor(difference / BYTES_PER_ROW) === index;
  return m(
    '.fm-hex-row',
    {
      key: index,
      role: 'row',
      class: current ? 'fm-hex-current' : '',
      style: { height: `${ROW_HEIGHT}px` },
    },
    [
      m('span.fm-hex-offset', offset.toString(16).padStart(8, '0')),
      cells(session, 'left', offset),
      cells(session, 'right', offset),
    ],
  );
}

export const HexDiffView: FactoryComponent<{ readonly session: HexDiffSession }> = () => ({
  view: ({ attrs: { session } }) => {
    const difference = session.difference();
    const failure = session.failure();
    return [
      m('.fm-diff-toolbar', [
        m(
          'button.fm-diff-nav',
          {
            type: 'button',
            disabled: session.exhausted() || session.searching(),
            title: 'F7',
            'aria-keyshortcuts': 'F7',
            onclick: () => session.next(),
          },
          t('fileDiff', 'nextDifference'),
        ),
        m(
          'span.fm-diff-summary',
          { role: 'status' },
          difference === undefined
            ? t('fileDiff', 'binaryIdentical')
            : session.exhausted()
              ? t('fileDiff', 'noMoreDifferences', { offset: difference })
              : t('fileDiff', 'binaryDifferent', { offset: difference }),
        ),
      ]),
      failure === undefined && !session.sources.left.failed() && !session.sources.right.failed()
        ? undefined
        : m(
            'p.fm-field-error',
            { role: 'alert' },
            t('fileDiff', 'failed', { message: failure ?? '' }),
          ),
      m(VirtualRows, {
        rowCount: session.rowCount,
        rowHeight: ROW_HEIGHT,
        label: t('fileDiff', 'title'),
        reveal: session.reveal(),
        onRange: (start, end) => {
          session.sources.left.ensure(start * BYTES_PER_ROW, end * BYTES_PER_ROW);
          session.sources.right.ensure(start * BYTES_PER_ROW, end * BYTES_PER_ROW);
        },
        renderRow: (index) => hexRow(session, index),
      }),
    ];
  },
});
