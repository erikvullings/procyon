import m, { type FactoryComponent } from 'mithril';
import type { PhotosClient } from '../../api/client/photos-client';
import type { WorkspaceClient } from '../../api/client/workspace-client';
import { errorText, t } from '../../i18n';
import { formatNumber } from '../../i18n/format';
import type { Location, PhotoHit } from '../../models';
import { thumbnailMimeType } from '../../utilities/image-mime';
import { facesReady } from './faces-controller';
import {
  createPhotoSourceController,
  type PhotoSourceClient,
  type PhotoSourceController,
} from './photo-source-controller';
import { PhotoSourceView } from './photo-source-view';

export interface PhotoSearchPanelAttrs {
  readonly client: Pick<PhotosClient, 'searchPhotos'> &
    Partial<Pick<PhotosClient, 'searchPhotosOfPerson' | 'getFacesComponent'>> &
    Partial<PhotoSourceClient> &
    Pick<WorkspaceClient, 'getThumbnail'>;
  /** The folder "by source" searches; the active folder of the pane. */
  readonly currentFolder?: Location | undefined;
  /** Hands photos to the normal confirmed recycle-bin delete flow (task 0431). */
  readonly onDeletePhotos?: (locations: readonly Location[]) => Promise<unknown>;
  /** Opens a photo in the active pane. */
  readonly onOpen?: (location: Location) => void;
}

const RESULT_LIMIT = 60;

/** Whether the host can classify photos by source (HTTP, Tauri and mock all can). */
function sourceAvailable<C extends Partial<PhotoSourceClient>>(
  client: C,
): client is C & PhotoSourceClient {
  return (
    client.listPhotosBySource !== undefined &&
    client.selectPhotosBySource !== undefined &&
    client.markPhotosMine !== undefined
  );
}

function dataUri(bytes: Uint8Array): string {
  let binary = '';
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return `data:${thumbnailMimeType(bytes)};base64,${btoa(binary)}`;
}

export function photoFileName(location: Location): string {
  const last = location.uri.split('/').pop() ?? location.uri;
  try {
    return decodeURIComponent(last);
  } catch {
    return last;
  }
}

interface ThumbnailAttrs {
  readonly client: Pick<WorkspaceClient, 'getThumbnail'>;
  readonly location: Location;
}

export const PhotoThumbnail: FactoryComponent<ThumbnailAttrs> = (initial) => {
  let source: string | undefined;
  let missing = false;
  void initial.attrs.client
    .getThumbnail(initial.attrs.location.uri, 'medium')
    .then((bytes) => {
      if (bytes === undefined) missing = true;
      else source = dataUri(bytes);
    })
    .catch(() => {
      missing = true;
    })
    .finally(() => m.redraw());
  return {
    view: ({ attrs }) =>
      source === undefined
        ? m('.fm-photo-hit__placeholder', { class: missing ? 'is-missing' : '' })
        : m('img.fm-photo-hit__image', {
            src: source,
            alt: photoFileName(attrs.location),
            draggable: false,
          }),
  };
};

/**
 * "Photos" mode of the knowledge search: describe a picture, get thumbnails. Photo hits are their
 * own type and are never ranked against document evidence (rank fusion is out of scope, task 0425).
 */
export const PhotoSearchPanel: FactoryComponent<PhotoSearchPanelAttrs> = () => {
  let query = '';
  let hits: readonly PhotoHit[] | undefined;
  let error: string | undefined;
  let busy = false;
  let generation = 0;
  let mode: 'description' | 'person' | 'source' = 'description';
  let sourceController: PhotoSourceController | undefined;
  /** Whether faces are turned on and installed; unknown until the person asks for a person. */
  let facesAvailable: boolean | undefined;

  function setMode(next: 'description' | 'person' | 'source', attrs: PhotoSearchPanelAttrs): void {
    if (next === mode) return;
    mode = next;
    generation += 1;
    busy = false;
    hits = undefined;
    error = undefined;
    if (next === 'person' && attrs.client.getFacesComponent !== undefined) {
      void attrs.client
        .getFacesComponent()
        .then((status) => {
          facesAvailable = facesReady(status);
        })
        .catch(() => {
          facesAvailable = false;
        })
        .finally(() => m.redraw());
    }
  }

  function sourceControllerFor(
    attrs: PhotoSearchPanelAttrs,
    client: PhotoSourceClient,
  ): PhotoSourceController {
    sourceController ??= createPhotoSourceController({
      client,
      folder: attrs.currentFolder,
      onDelete: attrs.onDeletePhotos,
      redraw: () => m.redraw(),
    });
    return sourceController;
  }

  async function run(attrs: PhotoSearchPanelAttrs): Promise<void> {
    if (query.trim().length === 0 || busy) return;
    generation += 1;
    const token = generation;
    busy = true;
    error = undefined;
    try {
      const found =
        mode === 'person' && attrs.client.searchPhotosOfPerson !== undefined
          ? await attrs.client.searchPhotosOfPerson(query.trim(), RESULT_LIMIT)
          : await attrs.client.searchPhotos(query.trim(), RESULT_LIMIT);
      if (token === generation) hits = found;
    } catch (cause: unknown) {
      if (token === generation) {
        hits = undefined;
        error = errorText(cause);
      }
    } finally {
      if (token === generation) busy = false;
      m.redraw();
    }
  }

  return {
    onremove: () => {
      generation += 1;
      sourceController?.dispose();
    },
    view: ({ attrs }) =>
      m('section.fm-photo-search', { 'aria-label': t('photoAnnotation', 'photos') }, [
        attrs.client.searchPhotosOfPerson === undefined && !sourceAvailable(attrs.client)
          ? undefined
          : m('.fm-photo-search__modes', { role: 'group' }, [
              m(
                'button.btn-flat.fm-photo-search__mode-description',
                {
                  type: 'button',
                  'aria-pressed': String(mode === 'description'),
                  onclick: () => setMode('description', attrs),
                },
                t('photoAnnotation', 'photosHint'),
              ),
              attrs.client.searchPhotosOfPerson === undefined
                ? undefined
                : m(
                    'button.btn-flat.fm-photo-search__mode-person',
                    {
                      type: 'button',
                      'aria-pressed': String(mode === 'person'),
                      onclick: () => setMode('person', attrs),
                    },
                    t('photoAnnotation', 'searchByPerson'),
                  ),
              sourceAvailable(attrs.client)
                ? m(
                    'button.btn-flat.fm-photo-search__mode-source',
                    {
                      type: 'button',
                      'aria-pressed': String(mode === 'source'),
                      onclick: () => setMode('source', attrs),
                    },
                    t('photoSource', 'open'),
                  )
                : undefined,
            ]),
        mode === 'source' && sourceAvailable(attrs.client)
          ? m(PhotoSourceView, {
              client: attrs.client,
              controller: sourceControllerFor(attrs, attrs.client),
              canDelete: attrs.onDeletePhotos !== undefined,
              onOpen: attrs.onOpen,
            })
          : undefined,
        mode === 'person' && facesAvailable === false
          ? m('p.fm-photo-search__faces-unavailable', { role: 'status' }, [
              t('photoAnnotation', 'facesUnavailable'),
              ' ',
              t('faces', 'unavailable'),
            ])
          : undefined,
        mode === 'source'
          ? undefined
          : m('input.fm-photo-search__input', {
              type: 'search',
              value: query,
              placeholder: t('photoAnnotation', mode === 'person' ? 'personHint' : 'photosHint'),
              'aria-label': t('photoAnnotation', mode === 'person' ? 'personHint' : 'photosHint'),
              oninput: (event: InputEvent) => {
                query = (event.currentTarget as HTMLInputElement).value;
              },
              onkeydown: (event: KeyboardEvent) => {
                event.stopPropagation();
                if (event.key === 'Enter' && !event.isComposing) {
                  event.preventDefault();
                  void run(attrs);
                }
              },
            }),
        error === undefined ? undefined : m('p.fm-knowledge-error', { role: 'alert' }, error),
        busy
          ? m('p.fm-knowledge-status', { role: 'status' }, t('knowledgeSearch', 'searching'))
          : undefined,
        hits !== undefined && hits.length === 0 && !busy
          ? m('p.fm-knowledge-status', { role: 'status' }, t('photoAnnotation', 'noPhotoHits'))
          : undefined,
        m(
          'ul.fm-photo-hits',
          (hits ?? []).map((hit) =>
            m(
              'li.fm-photo-hit',
              { key: hit.location.uri, title: hit.location.uri },
              m(
                'button.fm-photo-hit__button',
                { type: 'button', onclick: () => attrs.onOpen?.(hit.location) },
                [
                  m(PhotoThumbnail, { client: attrs.client, location: hit.location }),
                  m('span.fm-photo-hit__name', photoFileName(hit.location)),
                  m(
                    'span.fm-photo-hit__score',
                    t('photoAnnotation', 'photoScore', { score: formatNumber(hit.score, 2) }),
                  ),
                ],
              ),
            ),
          ),
        ),
      ]),
  };
};
