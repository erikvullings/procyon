import m, { type FactoryComponent } from 'mithril';
import type { PhotosClient } from '../../api/client/photos-client';
import { t } from '../../i18n';
import type { Location, PhotoRecord, PhotoSourcedText } from '../../models';

export interface PhotoRecordViewAttrs {
  readonly record: PhotoRecord;
}

function badge(source: PhotoSourcedText['source']) {
  return m(
    `span.fm-photo-source.is-${source}`,
    t('photoAnnotation', source === 'xmp' ? 'sourceXmp' : 'sourceGenerated'),
  );
}

function sourcedList(label: string, items: readonly PhotoSourcedText[]) {
  if (items.length === 0) return undefined;
  return m('.fm-photo-record__field', [
    m('strong', `${label}: `),
    m(
      'ul.fm-photo-record__values',
      items.map((item) =>
        m('li', { key: `${item.source}|${item.value}` }, [item.value, ' ', badge(item.source)]),
      ),
    ),
  ]);
}

/** A photo's description, tags and people, each with an XMP or generated badge (task 0425). */
export const PhotoRecordView: FactoryComponent<PhotoRecordViewAttrs> = () => ({
  view: ({ attrs: { record } }) =>
    m('.fm-photo-record', [
      m('h4', t('photoAnnotation', 'recordTitle')),
      record.description === undefined || record.description === null
        ? undefined
        : m('.fm-photo-record__field', [
            m('strong', `${t('photoAnnotation', 'recordDescription')}: `),
            record.description.value,
            ' ',
            badge(record.description.source),
          ]),
      sourcedList(t('photoAnnotation', 'recordTags'), record.tags),
      sourcedList(t('photoAnnotation', 'recordPersons'), record.persons),
    ]),
});

export interface PhotoRecordSectionAttrs {
  readonly client: Pick<PhotosClient, 'getPhotoRecord'>;
  readonly location: Location;
}

/**
 * Loads and shows the annotation of one photo inside the image metadata viewer. Nothing is shown
 * for a photo that is not in the index, or when the host has no photo capability.
 */
export const PhotoRecordSection: FactoryComponent<PhotoRecordSectionAttrs> = (initial) => {
  let record: PhotoRecord | undefined;
  let loadedUri = '';
  let generation = 0;

  function load(attrs: PhotoRecordSectionAttrs): void {
    if (loadedUri === attrs.location.uri) return;
    loadedUri = attrs.location.uri;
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
    view: () => (record === undefined ? undefined : m(PhotoRecordView, { record })),
  };
};
