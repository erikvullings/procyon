import m, { type FactoryComponent } from 'mithril';
import type { WorkspaceClient } from '../../api/client/workspace-client';
import { trashIcon } from '../../components/tabler-icons';
import { tooltip } from '../../components/tooltip';
import { t } from '../../i18n';
import { formatDateTime } from '../../i18n/format';
import type { DiskUsageComparison, Location, SavedDiskUsageScan } from '../../models';

export type DiskUsageHistoryClient = Pick<
  WorkspaceClient,
  | 'saveDiskUsageScan'
  | 'listSavedDiskUsageScans'
  | 'deleteSavedDiskUsageScan'
  | 'compareDiskUsageScan'
>;

export interface DiskUsageHistoryAttrs {
  readonly client: DiskUsageHistoryClient;
  /** The finished scan shown. */
  readonly scanId: string;
  readonly location: Location;
  /** The chosen comparison, or `undefined` when none is shown. */
  readonly onComparison: (comparison: DiskUsageComparison | undefined) => void;
}

/** Status-bar controls that save the shown scan and compare it with an earlier one. */
export const DiskUsageHistory: FactoryComponent<DiskUsageHistoryAttrs> = () => {
  let scans: readonly SavedDiskUsageScan[] = [];
  let selected = '';
  let busy = false;
  let failure: string | undefined;
  let shownScanId: string | undefined;

  async function run(work: () => Promise<void>): Promise<void> {
    busy = true;
    failure = undefined;
    try {
      await work();
    } catch (error) {
      console.warn('Disk-usage history request failed', error);
      failure = t('diskUsage', 'historyFailed');
    } finally {
      busy = false;
      m.redraw();
    }
  }

  async function refresh(attrs: DiskUsageHistoryAttrs): Promise<void> {
    scans = (await attrs.client.listSavedDiskUsageScans({ location: attrs.location })).scans;
  }

  function clear(attrs: DiskUsageHistoryAttrs): void {
    selected = '';
    attrs.onComparison(undefined);
  }

  /** A different scan (a rescan or another folder) drops the comparison and reloads the list. */
  function follow(attrs: DiskUsageHistoryAttrs): void {
    if (shownScanId === attrs.scanId) return;
    shownScanId = attrs.scanId;
    scans = [];
    clear(attrs);
    void run(() => refresh(attrs));
  }

  return {
    oncreate: ({ attrs }) => follow(attrs),
    onupdate: ({ attrs }) => follow(attrs),
    view: ({ attrs }) =>
      m('.fm-disk-usage-history', [
        m(
          'button.btn-flat.fm-disk-usage-status-action.fm-disk-usage-save',
          {
            type: 'button',
            disabled: busy,
            onclick: () =>
              void run(async () => {
                await attrs.client.saveDiskUsageScan({ scanId: attrs.scanId });
                await refresh(attrs);
              }),
          },
          t('diskUsage', 'saveScan'),
        ),
        scans.length === 0
          ? undefined
          : m(
              'select.browser-default.fm-disk-usage-compare',
              {
                'aria-label': t('diskUsage', 'compareWith'),
                disabled: busy,
                value: selected,
                onchange: (event: Event) => {
                  const savedId = (event.target as HTMLSelectElement).value;
                  if (savedId === '') {
                    clear(attrs);
                    return;
                  }
                  selected = savedId;
                  void run(async () => {
                    attrs.onComparison(
                      await attrs.client.compareDiskUsageScan({ scanId: attrs.scanId, savedId }),
                    );
                  });
                },
              },
              [
                m('option', { value: '' }, t('diskUsage', 'compareWith')),
                ...scans.map((scan) =>
                  m('option', { value: scan.id }, formatDateTime(scan.createdAt)),
                ),
              ],
            ),
        selected === ''
          ? undefined
          : tooltip(
              t('diskUsage', 'deleteSavedScan'),
              m(
                'button.btn-flat.btn-icon.fm-disk-usage-status-action.fm-disk-usage-forget',
                {
                  type: 'button',
                  'aria-label': t('diskUsage', 'deleteSavedScan'),
                  disabled: busy,
                  onclick: () => {
                    const id = selected;
                    clear(attrs);
                    void run(async () => {
                      await attrs.client.deleteSavedDiskUsageScan({ id });
                      await refresh(attrs);
                    });
                  },
                },
                trashIcon({ size: 14 }),
              ),
            ),
        failure === undefined
          ? undefined
          : m('span.fm-disk-usage-history-failure', { role: 'alert' }, failure),
      ]),
  };
};
