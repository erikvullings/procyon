import m, { type FactoryComponent } from 'mithril';
import type { WorkspaceClient } from '../../api/client/workspace-client';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { createSortableTable } from '../../components/sortable-table';
import { type MapOrList, viewToggle } from '../../components/view-toggle';
import { t } from '../../i18n';
import type { PhotoClusterPoint } from '../../models';
import { type ClusterSelection, createScatter, type ScatterPoint } from '../semantic/scatter';
import { themeColour } from '../semantic/themes-model';
import type { PhotoClusterController } from './photo-cluster-controller';
import { PhotoThumbnail, photoFileName } from './photo-search-panel';
import './photo-cluster.css';

export interface PhotoClusterDialogAttrs {
  readonly controller: PhotoClusterController;
  readonly client: Pick<WorkspaceClient, 'getThumbnail'>;
}

/** A map point that remembers the photo it stands for. */
interface PhotoMapPoint extends ScatterPoint {
  readonly photo: PhotoClusterPoint;
}

const PhotoScatter = createScatter<PhotoMapPoint>();
const PhotoTable = createSortableTable<PhotoMapPoint>();
/** Thumbnails listed for the selected cluster; more are counted, not drawn. */
const MAX_LISTED = 120;

function numberField(
  label: string,
  value: number,
  options: { min: number; max: number; step: number },
  onChange: (value: number) => void,
): m.Children {
  return m('label.fm-photo-cluster__field', [
    m('span', label),
    m('input', {
      type: 'number',
      ...options,
      value,
      onchange: (event: Event) => onChange(Number((event.target as HTMLInputElement).value)),
    }),
  ]);
}

/**
 * The photo cluster map, laid out like the corpus theme view: a 2D map of points coloured by
 * cluster (the same scatter), a legend of the clusters, and the photos of what is selected.
 * The dialog and the theme view's photo mode both show it.
 */
export const PhotoClusterBody: FactoryComponent<PhotoClusterDialogAttrs> = () => {
  let mapPoints: readonly PhotoMapPoint[] = [];
  let mappedFrom: unknown;
  let mapAs: MapOrList = 'map';

  function pointsOf(controller: PhotoClusterController): readonly PhotoMapPoint[] {
    const result = controller.state.result;
    if (result !== mappedFrom) {
      mappedFrom = result;
      mapPoints = (result?.points ?? []).map((photo) => ({
        x: photo.x,
        y: photo.y,
        theme: photo.cluster,
        photo,
      }));
    }
    return mapPoints;
  }

  function settings(controller: PhotoClusterController): m.Children {
    const { options, phase } = controller.state;
    return m('.fm-photo-cluster__settings', [
      numberField(
        t('photoCluster', 'minClusters'),
        options.minClusters,
        { min: 1, max: 200, step: 1 },
        (minClusters) => controller.setOptions({ minClusters }),
      ),
      numberField(
        t('photoCluster', 'maxClusters'),
        options.maxClusters,
        { min: 1, max: 200, step: 1 },
        (maxClusters) => controller.setOptions({ maxClusters }),
      ),
      numberField(
        t('photoCluster', 'tagWeight'),
        options.tagWeight,
        { min: 0, max: 4, step: 0.1 },
        (tagWeight) => controller.setOptions({ tagWeight }),
      ),
      numberField(
        t('photoCluster', 'timeWeight'),
        options.timeWeight,
        { min: 0, max: 4, step: 0.1 },
        (timeWeight) => controller.setOptions({ timeWeight }),
      ),
      numberField(
        t('photoCluster', 'locationWeight'),
        options.locationWeight,
        { min: 0, max: 4, step: 0.1 },
        (locationWeight) => controller.setOptions({ locationWeight }),
      ),
      m(
        'button.btn-flat.photo-cluster__regroup',
        {
          type: 'button',
          disabled: phase === 'running',
          onclick: () => void controller.run(),
        },
        t('photoCluster', 'regroup'),
      ),
    ]);
  }

  function legend(controller: PhotoClusterController): m.Children {
    const { result, selectedCluster } = controller.state;
    return m(
      'ul.fm-photo-cluster__legend',
      (result?.clusters ?? []).map((cluster) =>
        m(
          'li',
          { key: cluster.index },
          m(
            'button.fm-themes-row',
            {
              type: 'button',
              'aria-pressed': String(selectedCluster === cluster.index),
              onclick: () =>
                controller.selectCluster(
                  selectedCluster === cluster.index ? undefined : cluster.index,
                ),
            },
            [
              m('span.fm-themes-swatch', { style: { background: themeColour(cluster.index) } }),
              m('span.fm-themes-row-label', [
                t('photoCluster', 'clusterLine', {
                  number: cluster.index + 1,
                  count: cluster.size,
                }),
                cluster.topTags.length === 0 ? '' : ` · ${cluster.topTags.join(', ')}`,
              ]),
            ],
          ),
        ),
      ),
    );
  }

  function thumbnail(attrs: PhotoClusterDialogAttrs, point: PhotoClusterPoint): m.Children {
    return m('figure.fm-photo-cluster__thumb', { key: point.location.uri }, [
      m(PhotoThumbnail, { client: attrs.client, location: point.location }),
      m('figcaption', photoFileName(point.location)),
    ]);
  }

  function details(attrs: PhotoClusterDialogAttrs): m.Children {
    const { controller } = attrs;
    const { selectedCluster, focused } = controller.state;
    const members = selectedCluster === undefined ? [] : controller.membersOf(selectedCluster);
    return m('.fm-photo-cluster__details', [
      m(
        '.fm-photo-cluster__focus',
        focused === undefined
          ? m('p.fm-themes-muted', t('photoCluster', 'hoverHint'))
          : thumbnail(attrs, focused),
      ),
      selectedCluster === undefined
        ? undefined
        : m('.fm-photo-cluster__members', [
            m('h4', t('photoCluster', 'related', { count: members.length })),
            m(
              '.fm-photo-cluster__grid',
              members.slice(0, MAX_LISTED).map((point) => thumbnail(attrs, point)),
            ),
            members.length > MAX_LISTED
              ? m(
                  'p.fm-themes-muted',
                  t('photoCluster', 'more', { count: members.length - MAX_LISTED }),
                )
              : undefined,
          ]),
    ]);
  }

  function folderCreation(controller: PhotoClusterController): m.Children {
    const { foldersPhase, foldersDone, foldersTotal, foldersError } = controller.state;
    return m('.fm-photo-cluster__folders', [
      m(
        'button.btn-flat.fm-photo-cluster__create-folders',
        {
          type: 'button',
          disabled: foldersPhase === 'applying' || foldersPhase === 'applied',
          onclick: () => void controller.createFolders(),
        },
        t('photoCluster', 'createFolders'),
      ),
      foldersPhase === 'applying'
        ? m('progress.fm-photo-cluster__progress', { max: foldersTotal, value: foldersDone })
        : undefined,
      foldersPhase === 'applying'
        ? m(
            'span.fm-photo-cluster__status',
            t('photoCluster', 'creatingFolders', { done: foldersDone, total: foldersTotal }),
          )
        : undefined,
      foldersPhase === 'applied'
        ? m(
            'span.fm-photo-cluster__status.fm-photo-cluster__folders-done',
            t('photoCluster', 'foldersCreated', { count: foldersDone }),
          )
        : undefined,
      foldersPhase === 'failed'
        ? m(
            'span.fm-photo-cluster__status.is-error',
            { role: 'alert' },
            foldersError ?? t('photoCluster', 'foldersFailed'),
          )
        : undefined,
    ]);
  }

  /** The map's photos as a table, for keyboard and screen-reader use (task 0530). */
  function photoList(
    controller: PhotoClusterController,
    points: readonly PhotoMapPoint[],
  ): m.Children {
    return m(PhotoTable, {
      caption: t('a11y', 'mapPoints'),
      rows: points,
      rowKey: (point) => point.photo.location.uri,
      onActivate: (point) => controller.pick(point.photo),
      columns: [
        {
          id: 'name',
          label: t('a11y', 'name'),
          value: (point) => photoFileName(point.photo.location),
        },
        {
          id: 'group',
          label: t('a11y', 'group'),
          value: (point) => point.photo.cluster + 1,
        },
      ],
    });
  }

  function content(attrs: PhotoClusterDialogAttrs): m.Children {
    const { controller } = attrs;
    const s = controller.state;
    const points = pointsOf(controller);
    const focusedPoint =
      s.focused === undefined ? undefined : points.find((point) => point.photo === s.focused);
    const selected: ClusterSelection = s.selectedCluster;
    return m('.fm-photo-cluster', [
      settings(controller),
      s.truncated ? m('p.fm-themes-notice', t('photoCluster', 'truncated')) : undefined,
      s.phase === 'running'
        ? m('p.fm-photo-cluster__status', t('photoCluster', 'running'))
        : undefined,
      s.phase === 'failed'
        ? m(
            'p.fm-photo-cluster__status.is-error',
            { role: 'alert' },
            s.error ?? t('photoCluster', 'failed'),
          )
        : undefined,
      s.phase === 'ready' && s.result !== undefined && s.result.points.length === 0
        ? m('p.fm-photo-cluster__status', t('photoCluster', 'none'))
        : undefined,
      s.phase === 'ready' && s.result !== undefined && s.result.points.length > 0
        ? m('.fm-themes-layout', [
            m('.fm-themes-map', [
              m('h4', t('photoCluster', 'mapHeading')),
              viewToggle(mapAs, (next) => {
                mapAs = next;
              }),
              mapAs === 'list'
                ? photoList(controller, points)
                : m(PhotoScatter, {
                    points,
                    selected,
                    hovered: focusedPoint,
                    onHover: (point) => controller.hover(point?.photo),
                    onPick: (point) => controller.pick(point.photo),
                  }),
              m('p.fm-themes-muted', t('photoCluster', 'mapLabel', { skipped: s.result.skipped })),
              legend(controller),
              controller.canCreateFolders ? folderCreation(controller) : undefined,
            ]),
            details(attrs),
          ])
        : undefined,
    ]);
  }

  return { view: ({ attrs }) => content(attrs) };
};

/** The photo cluster map in a dialog, for the folder a person is looking at. */
export const PhotoClusterDialog: FactoryComponent<PhotoClusterDialogAttrs> = () => ({
  view: ({ attrs }) => {
    const { controller } = attrs;
    return m(LazyModalPanel, {
      className: 'fm-dense-modal photo-cluster-modal',
      title: `${t('photoCluster', 'title')}: ${controller.state.folderName}`,
      role: 'dialog',
      isOpen: controller.state.visible,
      closeOnEsc: true,
      onToggle: (open: boolean) => {
        if (!open) controller.hide();
      },
      buttons: [
        {
          label: t('button', 'close'),
          className: 'photo-cluster__close',
          onclick: () => controller.hide(),
        },
      ],
      content: m(PhotoClusterBody, attrs),
    });
  },
});
