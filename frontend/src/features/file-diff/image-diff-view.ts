/** Visual comparison of two images: side by side, swipe, onion skin and difference. */
import m, { type FactoryComponent } from 'mithril';
import { t } from '../../i18n';
import { type ImageDiffSession, type ImageFact, imageDifferences } from './image-diff-session';
import type { Side } from './line-diff';

export type ImageMode = 'sideBySide' | 'swipe' | 'onion' | 'difference';
const MODES: readonly ImageMode[] = ['sideBySide', 'swipe', 'onion', 'difference'];

export interface ImageDiffViewAttrs {
  readonly session: ImageDiffSession;
  readonly names: Readonly<Record<Side, string>>;
}

const FACT_LABELS = {
  size: 'factSize',
  dimensions: 'factDimensions',
  cameraMake: 'factCameraMake',
  cameraModel: 'factCameraModel',
  dateTaken: 'factDateTaken',
  gpsLatitude: 'factLatitude',
  gpsLongitude: 'factLongitude',
} as const;

function factLabel(fact: ImageFact): string {
  const key = FACT_LABELS[fact.key as keyof typeof FACT_LABELS];
  return key === undefined ? fact.key : t('fileDiff', key);
}

export const ImageDiffView: FactoryComponent<ImageDiffViewAttrs> = () => {
  let mode: ImageMode = 'sideBySide';
  /** Position of the swipe divider, or opacity of the upper image, in percent. */
  let amount = 50;

  function picture(
    session: ImageDiffSession,
    side: Side,
    name: string,
    style: Record<string, string> = {},
  ): m.Children {
    const image = session.side(side);
    if (image.status === 'loading') return m('p', { role: 'status' }, t('fileDiff', 'loading'));
    if (image.status === 'failed') {
      return m('p.fm-field-error', { role: 'alert' }, t('fileDiff', 'imageFailed', { name }));
    }
    return m('img', {
      'data-side': side,
      src: image.url,
      alt: name,
      style,
      onload: (event: Event) => {
        const element = event.currentTarget as HTMLImageElement;
        session.setDimensions(side, {
          width: element.naturalWidth,
          height: element.naturalHeight,
        });
      },
    });
  }

  // Both images at one scale, anchored top left, so equal pixels lie on each other.
  function stage({ session, names }: ImageDiffViewAttrs): m.Children {
    const sizes = (['left', 'right'] as const).map((side) => {
      const image = session.side(side);
      return image.status === 'ready' ? image.dimensions : undefined;
    });
    const width = Math.max(1, ...sizes.map((size) => size?.width ?? 0));
    const height = Math.max(1, ...sizes.map((size) => size?.height ?? 0));
    const scaled = (index: number) => {
      const size = sizes[index];
      return size === undefined ? {} : { width: `${(size.width / width) * 100}%` };
    };
    const upper: Record<string, string> =
      mode === 'swipe'
        ? { clipPath: `inset(0 0 0 ${amount}%)` }
        : mode === 'onion'
          ? { opacity: String(amount / 100) }
          : { mixBlendMode: 'difference' };
    return m(
      `.fm-image-stage.fm-image-stage-${mode}`,
      { style: { aspectRatio: `${width} / ${height}` } },
      [
        // The upper layer fills the stage, so clipping is in stage percentages.
        m('.fm-image-layer', picture(session, 'left', names.left, scaled(0))),
        m('.fm-image-layer', { style: upper }, picture(session, 'right', names.right, scaled(1))),
      ],
    );
  }

  return {
    view: ({ attrs }) => {
      const { session, names } = attrs;
      const facts = imageDifferences(session.side('left'), session.side('right'));
      return m('.fm-image-diff', [
        m('.fm-diff-toolbar', [
          MODES.map((value) =>
            m(
              'button.fm-image-mode',
              {
                type: 'button',
                'data-mode': value,
                'aria-pressed': mode === value ? 'true' : 'false',
                onclick: () => {
                  mode = value;
                },
              },
              t('fileDiff', value),
            ),
          ),
          mode === 'swipe' || mode === 'onion'
            ? m('input.fm-image-amount', {
                type: 'range',
                min: 0,
                max: 100,
                value: amount,
                'aria-label': t('fileDiff', mode),
                oninput: (event: Event) => {
                  amount = Number((event.currentTarget as HTMLInputElement).value);
                },
              })
            : undefined,
        ]),
        mode === 'sideBySide'
          ? m('.fm-image-pair', [
              m('figure', [m('figcaption', names.left), picture(session, 'left', names.left)]),
              m('figure', [m('figcaption', names.right), picture(session, 'right', names.right)]),
            ])
          : stage(attrs),
        facts.length === 0
          ? undefined
          : m('table.fm-image-facts', [
              m(
                'tbody',
                facts.map((fact) =>
                  m('tr', { key: fact.key }, [
                    m('th', factLabel(fact)),
                    m('td', fact.left),
                    m('td', fact.right),
                  ]),
                ),
              ),
            ]),
      ]);
    },
  };
};
