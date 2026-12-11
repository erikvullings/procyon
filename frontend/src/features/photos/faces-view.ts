import m, { type FactoryComponent } from 'mithril';
import { tickBox } from '../../components/tick-box';
import { t } from '../../i18n';
import type { FaceCluster, FacePack, FacePackInfo, FacesComponentStatus } from '../../models';
import { calculateVisibleWindow } from '../directory-table/windowing';
import { FaceCropCache } from './face-crop-cache';
import {
  createFacesController,
  type FacesClient,
  type FacesController,
  type FacesState,
  facesReady,
} from './faces-controller';

export interface FacesManagementAttrs {
  readonly client: FacesClient;
  readonly onStatusChange?: (status: FacesComponentStatus) => void;
}

const ROW_HEIGHT = 64;
const LIST_HEIGHT = 384;
const OVERSCAN = 4;
const SAMPLES_PER_ROW = 3;

function packLabel(pack: FacePack): string {
  return t('faces', pack === 'default' ? 'packDefault' : 'packHigher');
}

function downloadMegabytes(info: FacePackInfo | undefined): number {
  const bytes = (info?.files ?? []).reduce((sum, file) => sum + file.approximateBytes, 0);
  return Math.max(1, Math.round(bytes / 1_000_000));
}

function crop(cache: FaceCropCache, faceId: string, className: string): m.Children {
  const url = cache.urlOf(faceId);
  return url === undefined
    ? m('span', { class: `${className} fm-people__crop--empty`, 'aria-hidden': 'true' })
    : m('img', { class: className, src: url, alt: '', draggable: false });
}

function clusterTitle(cluster: FaceCluster): string {
  return cluster.name ?? t('faces', 'unnamed');
}

function counts(cluster: FaceCluster): string {
  return `${t('faces', 'faceCount', cluster.faceCount)} · ${t('faces', 'photoCount', cluster.photoCount)}`;
}

function statusLine(status: FacesComponentStatus | undefined): string {
  if (status?.enabled === undefined || status.enabled === null) return t('faces', 'statusOff');
  if (status.installed === undefined || status.installed === null) {
    return t('faces', 'statusEnabled');
  }
  return t('faces', 'statusReady', { pack: packLabel(status.installed) });
}

function optInForm(controller: FacesController, state: FacesState) {
  const info = state.status?.packs.find((candidate) => candidate.id === state.pack);
  const needsLicence = info?.requiresLicenceAcceptance === true;
  const blocked = needsLicence && !state.licenceAccepted;
  const notInstallable = info !== undefined && !info.installable;
  const working = state.busy === 'enable' || state.busy === 'install';
  return m('.fm-faces__optin', [
    m('p.fm-faces__intro', t('faces', 'intro')),
    m('fieldset.fm-faces__packs', [
      m('legend', t('faces', 'packLabel')),
      (['default', 'higherAccuracy'] as const).map((pack) =>
        m('label.fm-faces__pack', { key: pack }, [
          m('input', {
            type: 'radio',
            name: 'fm-faces-pack',
            value: pack,
            checked: state.pack === pack,
            disabled: working,
            onchange: () => controller.choosePack(pack),
          }),
          ' ',
          packLabel(pack),
        ]),
      ),
    ]),
    needsLicence
      ? m('.fm-faces__licence', [
          m('p', t('faces', 'licenceNonCommercial')),
          (info?.files ?? []).map((file) =>
            m('p', { key: file.name }, [
              m(
                'a',
                { href: file.licence.url, target: '_blank', rel: 'noopener noreferrer' },
                t('faces', 'licenceLink', { name: `${file.name} (${file.licence.identifier})` }),
              ),
              file.licence.verified
                ? undefined
                : m('small.fm-faces__unverified', ` ${t('faces', 'licenceUnverified')}`),
            ]),
          ),
          tickBox({
            className: 'fm-faces__licence-accept',
            checked: state.licenceAccepted,
            disabled: working,
            onToggle: (checked) => controller.setLicenceAccepted(checked),
            label: t('faces', 'licenceAccept'),
          }),
        ])
      : undefined,
    notInstallable
      ? m('p.fm-faces__not-pinned', { role: 'status' }, t('faces', 'notPinned'))
      : m('p.fm-faces__size', t('faces', 'downloadSize', { size: downloadMegabytes(info) })),
    m(
      'button.btn.fm-faces__turn-on',
      {
        type: 'button',
        disabled: working || blocked || notInstallable,
        onclick: () => void controller.turnOn(),
      },
      state.busy === 'install' || state.busy === 'enable'
        ? t('faces', 'downloading')
        : t('faces', 'turnOn'),
    ),
  ]);
}

function removeSection(controller: FacesController, state: FacesState) {
  if (state.confirmRemove) {
    return m('.fm-faces__confirm', { role: 'alertdialog' }, [
      m('p', t('faces', 'removeConfirm')),
      m(
        'button.btn.fm-faces__confirm-remove',
        {
          type: 'button',
          disabled: state.busy === 'remove',
          onclick: () => void controller.remove(),
        },
        t('faces', 'removeConfirmYes'),
      ),
      m(
        'button.btn-flat.fm-faces__cancel-remove',
        { type: 'button', onclick: () => controller.askRemove(false) },
        t('faces', 'cancel'),
      ),
    ]);
  }
  return m(
    'button.btn-flat.fm-faces__remove',
    { type: 'button', onclick: () => controller.askRemove(true) },
    t('faces', 'remove'),
  );
}

function clusterRow(
  controller: FacesController,
  cache: FaceCropCache,
  state: FacesState,
  cluster: FaceCluster,
) {
  const suggestion =
    (cluster.name === undefined || cluster.name === null) && cluster.suggestedName
      ? cluster.suggestedName
      : undefined;
  return m('li.fm-people__row', { key: cluster.id, style: { height: `${ROW_HEIGHT}px` } }, [
    tickBox({
      checked: state.selectedClusters.includes(cluster.id),
      name: `${t('faces', 'select')}: ${clusterTitle(cluster)}`,
      onToggle: () => controller.toggleCluster(cluster.id),
    }),
    m(
      '.fm-people__samples',
      cluster.sampleFaceIds
        .slice(0, SAMPLES_PER_ROW)
        .map((faceId) => m('span', { key: faceId }, crop(cache, faceId, 'fm-people__crop'))),
    ),
    m('.fm-people__summary', [
      m(
        'strong.fm-people__name',
        { class: cluster.name ? '' : 'is-unnamed' },
        clusterTitle(cluster),
      ),
      m('small.fm-people__counts', counts(cluster)),
      suggestion === undefined
        ? undefined
        : m('small.fm-people__suggestion', [
            t('faces', 'suggestion', { name: suggestion }),
            ' ',
            m(
              'button.btn-flat.fm-people__use-suggestion',
              {
                type: 'button',
                disabled: state.busy !== undefined,
                onclick: () => void controller.name(cluster.id, suggestion),
              },
              t('faces', 'useSuggestion'),
            ),
          ]),
    ]),
    m(
      'button.btn-flat.fm-people__open',
      { type: 'button', onclick: () => controller.openCluster(cluster.id) },
      t('faces', 'open'),
    ),
  ]);
}

function clusterList(
  controller: FacesController,
  cache: FaceCropCache,
  state: FacesState,
  scrollTop: number,
  onScroll: (top: number) => void,
) {
  const window = calculateVisibleWindow({
    entryCount: state.clusters.length,
    rowHeight: ROW_HEIGHT,
    scrollTop,
    viewportHeight: LIST_HEIGHT,
    overscan: OVERSCAN,
  });
  const visible = state.clusters.slice(window.start, window.end);
  cache.retain(
    state.clusters
      .slice(window.start, window.end)
      .flatMap((cluster) => cluster.sampleFaceIds.slice(0, SAMPLES_PER_ROW)),
  );
  return m(
    '.fm-people__viewport',
    {
      style: { height: `${LIST_HEIGHT}px`, overflowY: 'auto' },
      onscroll: (event: Event) => onScroll((event.currentTarget as HTMLElement).scrollTop),
    },
    m(
      '.fm-people__spacer',
      { style: { height: `${window.totalHeight}px`, position: 'relative' } },
      [
        m(
          'ul.fm-people__rows',
          { style: { position: 'absolute', top: `${window.offsetTop}px`, left: 0, right: 0 } },
          visible.map((cluster) => clusterRow(controller, cache, state, cluster)),
        ),
      ],
    ),
  );
}

function clusterDetail(
  controller: FacesController,
  cache: FaceCropCache,
  state: FacesState,
  cluster: FaceCluster,
  draft: string,
  setDraft: (value: string) => void,
) {
  cache.retain(cluster.sampleFaceIds);
  const working = state.busy !== undefined;
  const picked = state.selectedFaces.length;
  return m('.fm-people__detail', [
    m(
      'button.btn-flat.fm-people__back',
      { type: 'button', onclick: () => controller.openCluster(undefined) },
      t('faces', 'back'),
    ),
    m('h5', clusterTitle(cluster)),
    m('small', counts(cluster)),
    m('.fm-people__name-form', [
      m('input.fm-people__name-input', {
        type: 'text',
        value: draft,
        placeholder: t('faces', 'nameLabel'),
        'aria-label': t('faces', 'nameLabel'),
        oninput: (event: InputEvent) => setDraft((event.currentTarget as HTMLInputElement).value),
        onkeydown: (event: KeyboardEvent) => {
          event.stopPropagation();
          if (event.key === 'Enter' && !event.isComposing) {
            event.preventDefault();
            void controller.name(cluster.id, draft);
          }
        },
      }),
      m(
        'button.btn.fm-people__save-name',
        {
          type: 'button',
          disabled: working || draft.trim().length === 0,
          onclick: () => void controller.name(cluster.id, draft),
        },
        t('faces', 'save'),
      ),
      cluster.name
        ? m(
            'button.btn-flat.fm-people__clear-name',
            {
              type: 'button',
              disabled: working,
              onclick: () => void controller.name(cluster.id, undefined),
            },
            t('faces', 'clearName'),
          )
        : undefined,
    ]),
    m('small', t('faces', 'nameHint')),
    m('p.fm-people__hint', t('faces', 'splitHint')),
    m(
      'ul.fm-people__faces',
      cluster.sampleFaceIds.map((faceId) =>
        m('li.fm-people__face', { key: faceId }, [
          tickBox({
            checked: state.selectedFaces.includes(faceId),
            name: `${t('faces', 'select')}: ${faceId}`,
            onToggle: () => controller.toggleFace(faceId),
          }),
          crop(cache, faceId, 'fm-people__crop fm-people__crop--large'),
        ]),
      ),
    ),
    m('.fm-people__actions', [
      m(
        'button.btn.fm-people__split',
        {
          type: 'button',
          disabled: working || picked === 0 || picked >= cluster.faceCount,
          onclick: () => void controller.split(),
        },
        t('faces', 'split', { count: picked }),
      ),
      m(
        'button.btn-flat.fm-people__reject-faces',
        {
          type: 'button',
          disabled: working || picked === 0,
          onclick: () => void controller.rejectSelectedFaces(),
        },
        t('faces', 'rejectFaces', { count: picked }),
      ),
      m(
        'button.btn-flat.fm-people__reject-cluster',
        {
          type: 'button',
          disabled: working,
          onclick: () => void controller.rejectCluster(cluster.id),
        },
        t('faces', 'rejectCluster'),
      ),
    ]),
  ]);
}

function peopleScreen(
  controller: FacesController,
  cache: FaceCropCache,
  state: FacesState,
  scrollTop: number,
  onScroll: (top: number) => void,
  draft: string,
  setDraft: (value: string) => void,
) {
  const open = state.clusters.find((cluster) => cluster.id === state.openClusterId);
  if (open !== undefined) return clusterDetail(controller, cache, state, open, draft, setDraft);
  if (state.clusters.length === 0) {
    return state.busy === 'loading'
      ? m('p', { role: 'status' }, t('faces', 'loading'))
      : m('p.fm-people__empty', { role: 'status' }, t('faces', 'peopleNone'));
  }
  return m('.fm-people__list', [
    m('p.fm-people__hint', t('faces', 'mergeHint')),
    m(
      'button.btn.fm-people__merge',
      {
        type: 'button',
        disabled: state.busy !== undefined || state.selectedClusters.length < 2,
        onclick: () => void controller.merge(),
      },
      t('faces', 'merge', { count: state.selectedClusters.length }),
    ),
    clusterList(controller, cache, state, scrollTop, onScroll),
    state.clusters.length < state.clusterTotal
      ? m(
          'button.btn-flat.fm-people__more',
          {
            type: 'button',
            disabled: state.busy !== undefined,
            onclick: () => void controller.loadMore(),
          },
          t('faces', 'showMore'),
        )
      : undefined,
  ]);
}

/**
 * Settings section for face recognition (task 0427): the opt-in with its licence gate, removal,
 * and, once the models are installed, the People screen. Naming is always the person's choice.
 */
export const FacesManagement: FactoryComponent<FacesManagementAttrs> = (initial) => {
  const controller = createFacesController(
    initial.attrs.client,
    () => m.redraw(),
    initial.attrs.onStatusChange,
  );
  const cache = new FaceCropCache(initial.attrs.client, () => m.redraw());
  let scrollTop = 0;
  let draft = '';
  let draftFor: number | undefined;
  void controller.refresh();

  return {
    onremove: () => {
      controller.dispose();
      cache.dispose();
    },
    view: () => {
      const state = controller.state();
      if (state.openClusterId !== draftFor) {
        draftFor = state.openClusterId;
        draft = state.clusters.find((cluster) => cluster.id === draftFor)?.name ?? '';
      }
      const ready = facesReady(state.status);
      return m('section.fm-faces', { 'aria-label': t('faces', 'title') }, [
        m('h4', t('faces', 'title')),
        m('p.fm-faces__status', { role: 'status' }, statusLine(state.status)),
        state.status?.enabled && !state.status.workerReady && ready
          ? m('p.fm-faces__restart', t('faces', 'restartNeeded'))
          : undefined,
        state.error === undefined
          ? undefined
          : m('p.fm-knowledge-error.fm-faces__error', { role: 'alert' }, state.error),
        state.notice === undefined
          ? undefined
          : m('p.fm-knowledge-status.fm-faces__notice', { role: 'status' }, state.notice),
        state.status === undefined ? undefined : ready ? undefined : optInForm(controller, state),
        ready
          ? m('.fm-people', [
              m('h5', t('faces', 'peopleTitle')),
              peopleScreen(
                controller,
                cache,
                state,
                scrollTop,
                (top) => {
                  scrollTop = top;
                },
                draft,
                (value) => {
                  draft = value;
                },
              ),
            ])
          : undefined,
        state.status?.enabled || ready ? removeSection(controller, state) : undefined,
      ]);
    },
  };
};
