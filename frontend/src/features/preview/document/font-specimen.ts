/** A font specimen: its names, sample text at several sizes and a glyph grid (task 0520). */
import m, { type FactoryComponent } from 'mithril';
import { t } from '../../../i18n';
import { formatNumber } from '../../../i18n/format';
import type { FontInfo } from '../../../models';

export const SPECIMEN_SIZES = [12, 18, 24, 36, 48, 72] as const;

export interface FontSpecimenAttrs {
  readonly info: FontInfo;
  readonly bytes: Uint8Array;
}

let faces = 0;

export const FontSpecimen: FactoryComponent<FontSpecimenAttrs> = () => {
  faces += 1;
  const family = `fm-specimen-${faces}`;
  let face: FontFace | undefined;
  let failed = false;
  let removed = false;

  async function load(bytes: Uint8Array): Promise<void> {
    try {
      const loaded = await new FontFace(family, Uint8Array.from(bytes).buffer).load();
      if (removed) return;
      face = loaded;
      document.fonts.add(loaded);
    } catch {
      // The web view refuses some fonts the backend can still read.
      failed = true;
    }
    m.redraw();
  }

  return {
    oninit: ({ attrs }) => void load(attrs.bytes),
    onremove: () => {
      removed = true;
      if (face !== undefined) document.fonts.delete(face);
    },
    view: ({ attrs: { info } }) => {
      const style = { fontFamily: `'${family}'` };
      const facts = [
        ['fontFamily', info.family],
        ['fontStyle', info.style],
        ['fontVersion', info.version],
        ['fontCharacters', formatNumber(info.codepointCount)],
      ] as const;
      return m('.fm-font-specimen', [
        m(
          'dl.fm-document-facts',
          facts.map(([key, value]) =>
            value == null ? undefined : [m('dt', t('documentPreview', key)), m('dd', value)],
          ),
        ),
        failed ? m('p.fm-document-note', t('documentPreview', 'fontNotRendered')) : undefined,
        face === undefined
          ? undefined
          : [
              SPECIMEN_SIZES.map((size) =>
                m('.fm-font-sample', [
                  m('span.fm-font-size', `${size}`),
                  m(
                    'span',
                    { style: { ...style, fontSize: `${size}px` } },
                    t('documentPreview', 'fontSample'),
                  ),
                ]),
              ),
              m(
                '.fm-font-glyphs',
                { style },
                info.codepoints.map((codepoint) =>
                  m(
                    'span.fm-font-glyph',
                    { title: `U+${codepoint.toString(16).toUpperCase().padStart(4, '0')}` },
                    String.fromCodePoint(codepoint),
                  ),
                ),
              ),
            ],
      ]);
    },
  };
};
