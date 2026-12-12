import m, { type FactoryComponent } from 'mithril';
import type { PhotosClient } from '../../api/client/photos-client';
import { t } from '../../i18n';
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
    : `${method} · ${t('photoAnnotation', 'photoScore', { score: origin.score.toFixed(2) })}`;
}

/** Names of people come from XMP or from a face group the person named; never from a model. */
function badge(source: PhotoSourcedText['source'], fromFaces = false) {
  if (fromFaces && source === 'generated') {
    return m(
      'span.fm-photo-source.is-generated.is-faces',
      { title: t('photoAnnotation', 'facesProvenance') },
      t('photoAnnotation', 'sourceFaces'),
    );
  }
  return m(
    `span.fm-photo-source.is-${source}`,
    t('photoAnnotation', source === 'xmp' ? 'sourceXmp' : 'sourceGenerated'),
  );
}

function sourcedList(
  label: string,
  items: readonly PhotoSourcedText[],
  titleOf?: (value: string) => string | undefined,
  fromFaces = false,
) {
  if (items.length === 0) return undefined;
  return m('.fm-photo-record__field', [
    m('strong', `${label}: `),
    m(
      'ul.fm-photo-record__values',
      items.map((item) =>
        m(
          'li',
          {
            key: `${item.source}|${item.value}`,
            ...(item.source === 'generated' && titleOf?.(item.value) !== undefined
              ? { title: titleOf(item.value) }
              : {}),
          },
          [item.value, ' ', badge(item.source, fromFaces)],
        ),
      ),
    ),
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
            ' ',
            badge(record.description.source),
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
      sourcedList(t('photoAnnotation', 'recordTags'), record.tags, (value) =>
        tagTitle(record, value),
      ),
      sourcedList(t('photoAnnotation', 'recordPersons'), record.persons, undefined, true),
    ]),
});

/** The one-line annotation under a photo in the viewer: description, then tags (task 0425). */
function PhotoRecordStrip(record: PhotoRecord): m.Children {
  const description = record.description?.value;
  const tags = record.tags.map((tag) => tag.value);
  if (description === undefined && tags.length === 0) return undefined;
  return m(
    '.fm-photo-record.fm-photo-record--strip',
    { 'aria-label': t('photoAnnotation', 'recordTitle') },
    [
      description === undefined ? undefined : m('span.fm-photo-record__description', description),
      tags.length === 0 ? undefined : m('span.fm-photo-record__tags', tags.join(' · ')),
    ],
  );
}

export interface PhotoRecordSectionAttrs {
  /** A one-line summary under the photo, instead of the full section in the info panel. */
  readonly compact?: boolean;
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
      if (attrs.compact === true) return PhotoRecordStrip(record);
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
