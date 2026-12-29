import m, { type FactoryComponent } from 'mithril';
import type { PhotosClient } from '../../api/client/photos-client';
import { tooltip } from '../../components/tooltip';
import { getLocale, loadedCatalogue, t } from '../../i18n';
import { formatNumber } from '../../i18n/format';
import type { Location, PhotoRecord, PhotoSourcedText } from '../../models';
import { evidenceList, sourceLabel } from './photo-source-view';

export interface PhotoRecordViewAttrs {
  readonly record: PhotoRecord;
  /** Opens the photo a reused caption came from (task 0433). */
  readonly onOpenPhoto?: (location: Location) => void;
  /** Replaces a reused caption with a real one at the next captioning job. */
  readonly onReplaceCaption?: () => void;
}

/** The hover text of a generated tag: how it was made and how sure the model was. */
export function tagTitle(record: PhotoRecord, value: string): string | undefined {
  const origin = (record.tagOrigins ?? []).find((candidate) => candidate.tag === value);
  if (origin === undefined) return undefined;
  const method = t(
    'photoAnnotation',
    origin.method === 'zeroShot' ? 'methodZeroShot' : 'methodModel',
  );
  return origin.score === undefined || origin.score === null
    ? method
    : `${method} · ${t('photoAnnotation', 'photoScore', { score: formatNumber(origin.score, 2) })}`;
}

/** A built-in label in the interface language; a label the person typed stays as it is. */
export function labelName(text: string): string {
  const names = (loadedCatalogue(getLocale()) as unknown as { photoLabel?: Record<string, string> })
    .photoLabel;
  return names?.[text] ?? text;
}

/** One line of plain values, for example `Tags: beach, sunset`; no provenance badges. */
function plainList(
  label: string,
  items: readonly PhotoSourcedText[],
  nameOf: (value: string) => string = (value) => value,
) {
  if (items.length === 0) return undefined;
  return m('.fm-photo-record__field', [
    m('strong', `${label}: `),
    items.map((item) => nameOf(item.value)).join(', '),
  ]);
}

/** A photo's description, tags and people, each with an XMP or generated badge (task 0425). */
export const PhotoRecordView: FactoryComponent<PhotoRecordViewAttrs> = () => ({
  view: ({ attrs: { record, onOpenPhoto, onReplaceCaption } }) =>
    m('.fm-photo-record', [
      m('h4', t('photoAnnotation', 'recordTitle')),
      record.description === undefined || record.description === null
        ? undefined
        : m('.fm-photo-record__field', [
            m('strong', `${t('photoAnnotation', 'recordDescription')}: `),
            record.description.value,
            record.descriptionOrigin?.method === 'reused' && record.descriptionOrigin.from
              ? [
                  ' ',
                  m('span.fm-photo-record__reused', t('photoAnnotation', 'reusedCaption')),
                  ' ',
                  m(
                    'a.fm-photo-record__source',
                    {
                      href: '#',
                      onclick: (event: Event) => {
                        event.preventDefault();
                        if (record.descriptionOrigin?.from) {
                          onOpenPhoto?.(record.descriptionOrigin.from);
                        }
                      },
                    },
                    t('photoAnnotation', 'reusedCaptionOpen'),
                  ),
                  onReplaceCaption === undefined
                    ? undefined
                    : m(
                        'button.btn-flat.fm-photo-record__replace',
                        { type: 'button', onclick: onReplaceCaption },
                        t('photoAnnotation', 'replaceCaption'),
                      ),
                ]
              : undefined,
          ]),
      record.source === undefined || record.source === null
        ? undefined
        : m('.fm-photo-record__field.fm-photo-record__origin', [
            m('strong', `${t('photoSource', 'recordSource')}: `),
            m(`span.fm-photo-source.is-${record.source.source}`, sourceLabel(record.source.source)),
            record.source.mine
              ? m('span.fm-photo-record__mine', ` ${t('photoSource', 'mineMark')}`)
              : undefined,
            evidenceList(record.source.evidence),
          ]),
      plainList(t('photoAnnotation', 'recordTags'), record.tags, labelName),
      plainList(t('photoAnnotation', 'recordPersons'), record.persons),
    ]),
});

/** The viewer's status bar for a photo: description, then tags on one line (task 0425). */
function PhotoRecordStrip(record: PhotoRecord, withTags: boolean): m.Children {
  const description = record.description?.value;
  const tags = withTags ? record.tags.map((tag) => labelName(tag.value)) : [];
  if (description === undefined && tags.length === 0) return undefined;
  // The full caption and tags, in the app's tooltip when the line is cut short.
  const full = [description, tags.join(' · ')].filter((part) => part !== undefined && part !== '');
  return tooltip(
    full.join(' — '),
    m(
      '.fm-pane-status.fm-photo-record.fm-photo-record--strip',
      { 'aria-label': t('photoAnnotation', 'recordTitle') },
      [
        description === undefined ? undefined : m('span.fm-photo-record__description', description),
        tags.length === 0 ? undefined : m('span.fm-photo-record__tags', tags.join(' · ')),
      ],
    ),
    { style: { display: 'block', minWidth: '0', width: '100%' } },
  );
}

export interface PhotoRecordSectionAttrs {
  /** A one-line summary under the photo, instead of the full section in the info panel. */
  readonly compact?: boolean;
  /** Whether the one-line summary lists the tags after the caption. Defaults to true. */
  readonly withTags?: boolean;
  readonly client: Pick<PhotosClient, 'getPhotoRecord'> &
    Partial<Pick<PhotosClient, 'resetReusedPhotoCaptions'>>;
  readonly location: Location;
  readonly onOpenPhoto?: (location: Location) => void;
}

/**
 * Loads and shows the annotation of one photo inside the image metadata viewer. Nothing is shown
 * for a photo that is not in the index, or when the host has no photo capability.
 */
export const PhotoRecordSection: FactoryComponent<PhotoRecordSectionAttrs> = (initial) => {
  let record: PhotoRecord | undefined;
  let loadedUri = '';
  let generation = 0;

  let replaced = false;

  function load(attrs: PhotoRecordSectionAttrs): void {
    if (loadedUri === attrs.location.uri) return;
    loadedUri = attrs.location.uri;
    replaced = false;
    generation += 1;
    const token = generation;
    record = undefined;
    void attrs.client
      .getPhotoRecord(attrs.location)
      .then((found) => {
        if (token === generation) record = found;
      })
      .catch(() => {
        if (token === generation) record = undefined;
      })
      .finally(() => m.redraw());
  }

  load(initial.attrs);
  return {
    onbeforeupdate: ({ attrs }) => {
      load(attrs);
    },
    onremove: () => {
      generation += 1;
    },
    view: ({ attrs }) => {
      if (record === undefined) return undefined;
      if (attrs.compact === true) return PhotoRecordStrip(record, attrs.withTags !== false);
      const reset = attrs.client.resetReusedPhotoCaptions?.bind(attrs.client);
      return m(PhotoRecordView, {
        record,
        ...(attrs.onOpenPhoto === undefined ? {} : { onOpenPhoto: attrs.onOpenPhoto }),
        ...(reset === undefined || replaced
          ? {}
          : {
              onReplaceCaption: () => {
                void reset([attrs.location])
                  .then(() => {
                    replaced = true;
                  })
                  .finally(() => m.redraw());
              },
            }),
      });
    },
  };
};
