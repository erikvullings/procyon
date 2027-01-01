import m, { type Children } from 'mithril';
import type { FileManagerClient } from '../api/client/file-manager-client';
import { ChangeAttributesDialog } from '../features/attributes/change-attributes-dialog';
import { AudioTagsDialog } from '../features/audio-tags/audio-tags-dialog';
import { RulesDialog } from '../features/automation-rules/rules-dialog';
import { ComicCompressionDialog } from '../features/comic-compression/comic-compression-dialog';
import { SyncPlanDialog } from '../features/comparison/sync-plan-dialog';
import { FaviconDialog } from '../features/favicon/favicon-dialog';
import { FileDiffDialog } from '../features/file-diff/file-diff-dialog';
import { ConvertGeoDialog } from '../features/geo/convert-geo-dialog';
import { MinifyGeoDialog } from '../features/geo/minify-geo-dialog';
import { GitFileDialog } from '../features/git/git-file-dialog';
import { ImageBatchDialog } from '../features/image-batch/image-batch-dialog';
import { EditImageMetadataDialog } from '../features/image-metadata/edit-image-metadata-dialog';
import { LanShareDialog } from '../features/lan-share/lan-share-dialog';
import { LanTransferDialog } from '../features/lan-transfer/lan-transfer-dialog';
import { PdfToolsDialog } from '../features/pdf-tools/pdf-tools-dialog';
import { SavePlaylistDialog } from '../features/playlist/save-playlist-dialog';
import { PreviousVersionsDialog } from '../features/previous-versions/previous-versions-dialog';
import { RecipesDialog } from '../features/recipes/recipes-dialog';
import { JsonlIndexDialog } from '../features/semantic/jsonl-index-dialog';
import { SettingsTransferDialog } from '../features/settings-transfer/transfer-dialog';
import { ShareMenuDialog } from '../features/share/share-menu-dialog';
import { ShareLinkDialog } from '../features/share-link/share-link-dialog';
import { SaveSnapshotDialog } from '../features/snapshots/save-snapshot-dialog';
import { childLocation } from '../features/snapshots/snapshot-state';
import { CombineFilesDialog } from '../features/split/combine-files-dialog';
import { SplitFileDialog } from '../features/split/split-file-dialog';
import { SyncProfilesDialog } from '../features/sync-profiles/sync-profiles-dialog';
import { errorText, t } from '../i18n';
import type { EntrySummary, Location, PaneId, Settings } from '../models';
import { toast } from '../utilities/toast';
import type { createDialogWiring } from './dialogs-wiring';
import type { GitFilesWiring } from './git-files-wiring';
import { isOverlayOpen, setOverlay } from './overlays';
import { ui } from './panels';
import { requests, setRequest } from './requests';
import type { ShellState } from './shell-state';

/** One entry of the shell's dialog host: a named dialog and how to draw it. */
export interface ShellDialog {
  readonly id: string;
  /**
   * Whether the dialog is mounted at all. Absent means always mounted: most dialogs are
   * components that decide for themselves from their `request`/`open` attr whether to show.
   */
  readonly when?: () => boolean;
  readonly render: () => Children;
}

/** Draws the dialogs of a host table, skipping those whose `when` is false. */
export function renderShellDialogs(dialogs: readonly ShellDialog[]): Children[] {
  return dialogs.filter((dialog) => dialog.when?.() ?? true).map((dialog) => dialog.render());
}

export interface RequestDialogsContext {
  readonly shellState: ShellState;
  readonly client: FileManagerClient;
  readonly dialogWiring: ReturnType<typeof createDialogWiring>;
  readonly gitFiles: GitFilesWiring;
  readonly paneFolderLocations: () => { left?: Location; right?: Location };
  /** Shows a file in the viewer of `paneId`. */
  readonly openViewer: (paneId: PaneId, entry: EntrySummary) => void;
  readonly updateSettings: (update: (settings: Settings) => Settings) => Promise<void>;
}

/**
 * The dialogs the shell opens by setting a request payload (or an overlay flag) on its state:
 * snapshot, geo, diff, sync, split/combine, attributes, image metadata and playlist. Each closes
 * by clearing its request.
 */
export function requestDialogs(ctx: RequestDialogsContext): readonly ShellDialog[] {
  const { shellState, client, dialogWiring, paneFolderLocations, openViewer } = ctx;
  return [
    {
      id: 'SaveSnapshotDialog',
      render: () =>
        m(SaveSnapshotDialog, {
          request: requests(shellState).saveSnapshotRequest,
          onConfirm: (fileName, withChecksums) => {
            const request = requests(shellState).saveSnapshotRequest;
            setRequest(shellState, 'saveSnapshotRequest', undefined);
            if (request === undefined) return;
            void shellState.snapshotController?.start({
              type: 'create',
              root: request.root,
              destination: childLocation(request.directory, fileName),
              withChecksums,
            });
          },
          onCancel: () => {
            setRequest(shellState, 'saveSnapshotRequest', undefined);
          },
        }),
    },
    {
      id: 'MinifyGeoDialog',
      render: () =>
        m(MinifyGeoDialog, {
          request: requests(shellState).minifyGeoRequest,
          client: client,
          onApply: dialogWiring.confirmMinifyGeo,
          onCancel: () => {
            setRequest(shellState, 'minifyGeoRequest', undefined);
            m.redraw();
          },
        }),
    },
    {
      id: 'FileDiffDialog',
      render: () =>
        m(FileDiffDialog, {
          request: requests(shellState).fileDiffRequest,
          client: client,
          onClose: () => {
            setRequest(shellState, 'fileDiffRequest', undefined);
            m.redraw();
          },
        }),
    },
    {
      id: 'GitFileDialog',
      render: () =>
        m(GitFileDialog, {
          request: requests(shellState).gitRequest,
          client: client,
          onDiscard: () => void ctx.gitFiles.confirmDiscard(),
          onCommit: (message, amend) => void ctx.gitFiles.commit(message, amend),
          onShowCommit: (commit) => void ctx.gitFiles.showCommit(commit),
          onClose: () => ctx.gitFiles.close(),
        }),
    },
    {
      id: 'ShareLinkDialog',
      render: () =>
        m(ShareLinkDialog, {
          request: requests(shellState).shareLinkRequest,
          client: client,
          onCopy: (url) => {
            void navigator.clipboard?.writeText(url).catch(() => undefined);
          },
          onClose: () => {
            setRequest(shellState, 'shareLinkRequest', undefined);
            m.redraw();
          },
        }),
    },
    {
      id: 'PreviousVersionsDialog',
      render: () =>
        m(PreviousVersionsDialog, {
          request: requests(shellState).previousVersionsRequest,
          client: client,
          onChanged: () => {
            const paneId = ui(shellState).workspace?.activePaneId;
            if (paneId !== undefined) void shellState.navigation.load(paneId);
          },
          onShow: (location) => {
            const paneId = ui(shellState).workspace?.activePaneId;
            if (paneId !== undefined) void shellState.navigation.navigate(paneId, location);
            setRequest(shellState, 'previousVersionsRequest', undefined);
            m.redraw();
          },
          onOpen: (entry) => {
            const paneId = ui(shellState).workspace?.activePaneId;
            setRequest(shellState, 'previousVersionsRequest', undefined);
            if (paneId !== undefined) openViewer(paneId, entry);
            m.redraw();
          },
          onCompare: (earlier, current) => {
            setRequest(shellState, 'previousVersionsRequest', undefined);
            setRequest(shellState, 'fileDiffRequest', { left: earlier, right: current });
            m.redraw();
          },
          onClose: () => {
            setRequest(shellState, 'previousVersionsRequest', undefined);
            m.redraw();
          },
        }),
    },
    {
      id: 'SyncProfilesDialog',
      render: () =>
        m(SyncProfilesDialog, {
          open: isOverlayOpen(shellState, 'syncProfiles'),
          controller: shellState.syncProfileController,
          paneLocations: paneFolderLocations,
          onClose: () => {
            setOverlay(shellState, 'syncProfiles', false);
            m.redraw();
          },
        }),
    },
    {
      id: 'SyncPlanDialog',
      render: () => {
        const syncReview = shellState.syncProfileController.pendingReview();
        return m(SyncPlanDialog, {
          open: syncReview?.open === true,
          items: syncReview?.plan.items ?? [],
          applying: syncReview?.applying === true,
          ...(syncReview?.error === undefined ? {} : { error: syncReview.error }),
          onApply: (items) => {
            void shellState.syncProfileController.confirmReview(items);
          },
          onCancel: () => {
            void shellState.syncProfileController.dismissReview();
          },
        });
      },
    },
    {
      id: 'JsonlIndexDialog',
      render: () =>
        m(JsonlIndexDialog, {
          request: requests(shellState).jsonlIndexRequest,
          client,
          onAdded: (request) => {
            setRequest(shellState, 'jsonlIndexRequest', undefined);
            toast({ text: t('jsonlIndex', 'added', { name: request.name }) });
            m.redraw();
          },
          onCancel: () => {
            setRequest(shellState, 'jsonlIndexRequest', undefined);
            m.redraw();
          },
        }),
    },
    {
      id: 'SplitFileDialog',
      render: () =>
        m(SplitFileDialog, {
          request: requests(shellState).splitFileRequest,
          onSplit: dialogWiring.confirmSplitFile,
          onCancel: () => {
            setRequest(shellState, 'splitFileRequest', undefined);
            m.redraw();
          },
        }),
    },
    {
      id: 'CombineFilesDialog',
      render: () =>
        m(CombineFilesDialog, {
          request: requests(shellState).combineFilesRequest,
          client: client,
          onCombine: dialogWiring.confirmCombineFiles,
          onCancel: () => {
            setRequest(shellState, 'combineFilesRequest', undefined);
            m.redraw();
          },
        }),
    },
    {
      id: 'RecipesDialog',
      render: () =>
        m(RecipesDialog, {
          request: requests(shellState).recipesRequest,
          client,
          imagePresets: ui(shellState).currentSettings?.imagePresets ?? [],
          onCopy: (text) => {
            void navigator.clipboard
              ?.writeText(text)
              .then(() => toast({ text: t('recipes', 'copied') }))
              .catch(() => undefined);
          },
          onClose: () => {
            setRequest(shellState, 'recipesRequest', undefined);
            m.redraw();
          },
        }),
    },
    {
      id: 'RulesDialog',
      render: () =>
        m(RulesDialog, {
          request: requests(shellState).rulesRequest,
          client,
          onCopy: (text) => {
            void navigator.clipboard
              ?.writeText(text)
              .then(() => toast({ text: t('recipes', 'copied') }))
              .catch(() => undefined);
          },
          onClose: () => {
            setRequest(shellState, 'rulesRequest', undefined);
            m.redraw();
          },
        }),
    },
    {
      id: 'ShareMenuDialog',
      render: () =>
        m(ShareMenuDialog, {
          request: requests(shellState).shareMenuRequest,
          onCancel: () => {
            setRequest(shellState, 'shareMenuRequest', undefined);
            m.redraw();
          },
        }),
    },
    {
      id: 'LanShareDialog',
      render: () =>
        m(LanShareDialog, {
          request: requests(shellState).lanShareRequest,
          start: (request, minutes, receive) =>
            request.kind === 'server'
              ? shellState.client.createSharedLink(request.sources, minutes)
              : shellState.client.startLanShare(request.sources, minutes, receive),
          list: (kind) =>
            kind === 'server'
              ? shellState.client.listSharedLinks()
              : shellState.client.listLanShares(),
          stop: (kind, id) =>
            kind === 'server'
              ? shellState.client.revokeSharedLink(id)
              : shellState.client.stopLanShare(id),
          onCopy: (url) => {
            void navigator.clipboard?.writeText(url).catch(() => undefined);
          },
          onCancel: () => {
            setRequest(shellState, 'lanShareRequest', undefined);
            m.redraw();
          },
        }),
    },
    {
      id: 'LanTransferDialog',
      render: () =>
        m(LanTransferDialog, {
          request: requests(shellState).lanTransferRequest,
          status: () => shellState.client.lanStatus(),
          configure: (enabled, name) => shellState.client.configureLan(enabled, name),
          openPairing: () => shellState.client.openLanPairing(),
          closePairing: () => shellState.client.closeLanPairing(),
          pair: (device, code) => shellState.client.pairLanDevice(device, code),
          updatePeer: (device, name, folder) =>
            shellState.client.updateLanPeer(device, name, folder),
          removePeer: (device) => shellState.client.removeLanPeer(device),
          send: (device, sources) => shellState.client.sendToLanDevice(device, sources),
          accept: (offer, folder, policy) =>
            shellState.client.acceptLanOffer(offer, folder, policy),
          decline: (offer) => shellState.client.declineLanOffer(offer),
          onCancel: () => {
            setRequest(shellState, 'lanTransferRequest', undefined);
            m.redraw();
          },
        }),
    },
    {
      id: 'SettingsTransferDialog',
      render: () =>
        m(SettingsTransferDialog, {
          request: requests(shellState).settingsTransferRequest,
          exportSettings: (sections, folder) => shellState.client.exportSettings(sections, folder),
          preview: (file) => shellState.client.previewSettingsImport(file),
          importSettings: (file, choices) => shellState.client.importSettings(file, choices),
          listBackups: () => shellState.client.listSettingsBackups(),
          restoreBackup: (id) => shellState.client.restoreSettingsBackup(id),
          // Settings reach into most of the window; starting it again is the reliable refresh.
          onApplied: () => window.location.reload(),
          onCancel: () => {
            setRequest(shellState, 'settingsTransferRequest', undefined);
            m.redraw();
          },
        }),
    },
    {
      id: 'AudioTagsDialog',
      render: () =>
        m(AudioTagsDialog, {
          request: requests(shellState).audioTagsRequest,
          load: (locations) => shellState.client.readAudioTags(locations),
          onRun: dialogWiring.confirmAudioTags,
          onExtractCover: (location) => {
            void shellState.client
              .extractAudioCover(location)
              .then((saved) => {
                toast({
                  text: t('audioTags', 'coverSaved', {
                    name: decodeURIComponent(saved.uri.split('/').pop() ?? ''),
                  }),
                });
              })
              .catch((error: unknown) => {
                toast({ text: t('audioTags', 'failed', { message: errorText(error) }) });
              });
          },
          onCancel: () => {
            setRequest(shellState, 'audioTagsRequest', undefined);
            m.redraw();
          },
        }),
    },
    {
      id: 'PdfToolsDialog',
      render: () =>
        m(PdfToolsDialog, {
          request: requests(shellState).pdfToolsRequest,
          onRun: dialogWiring.confirmPdfTools,
          onCancel: () => {
            setRequest(shellState, 'pdfToolsRequest', undefined);
            m.redraw();
          },
        }),
    },
    {
      id: 'ImageBatchDialog',
      render: () =>
        m(ImageBatchDialog, {
          request: requests(shellState).imageBatchRequest,
          presets: ui(shellState).currentSettings?.imagePresets ?? [],
          onRun: dialogWiring.confirmImageBatch,
          onSavePreset: (name, transform) => {
            void ctx.updateSettings((settings) => {
              const others = (settings.imagePresets ?? []).filter((preset) => preset.name !== name);
              return {
                ...settings,
                imagePresets: transform === undefined ? others : [...others, { name, transform }],
              };
            });
          },
          onCancel: () => {
            setRequest(shellState, 'imageBatchRequest', undefined);
            m.redraw();
          },
        }),
    },
    {
      id: 'FaviconDialog',
      render: () =>
        m(FaviconDialog, {
          controller: requests(shellState).faviconController,
          onClose: () => {
            setRequest(shellState, 'faviconController', undefined);
            m.redraw();
          },
          notify: (message) => toast({ text: message }),
        }),
    },
    {
      id: 'ConvertGeoDialog',
      render: () =>
        m(ConvertGeoDialog, {
          request: requests(shellState).convertGeoRequest,
          client: client,
          onConvert: dialogWiring.confirmConvertGeo,
          onCancel: () => {
            setRequest(shellState, 'convertGeoRequest', undefined);
            m.redraw();
          },
        }),
    },
    {
      id: 'ChangeAttributesDialog',
      render: () =>
        m(ChangeAttributesDialog, {
          request: requests(shellState).changeAttributesRequest,
          client: client,
          onApply: dialogWiring.confirmChangeAttributes,
          onCancel: () => {
            setRequest(shellState, 'changeAttributesRequest', undefined);
            m.redraw();
          },
        }),
    },
    {
      id: 'ComicCompressionDialog',
      render: () =>
        m(ComicCompressionDialog, {
          request: requests(shellState).compressComicsRequest,
          onApply: dialogWiring.confirmCompressComics,
          onCancel: () => {
            setRequest(shellState, 'compressComicsRequest', undefined);
            m.redraw();
          },
        }),
    },
    {
      id: 'EditImageMetadataDialog',
      render: () =>
        m(EditImageMetadataDialog, {
          request: requests(shellState).editImageMetadataRequest,
          onApply: dialogWiring.confirmEditImageMetadata,
          onCancel: () => {
            setRequest(shellState, 'editImageMetadataRequest', undefined);
            m.redraw();
          },
        }),
    },
    {
      id: 'SavePlaylistDialog',
      render: () =>
        m(SavePlaylistDialog, {
          request: requests(shellState).savePlaylistRequest,
          onConfirm: dialogWiring.confirmSavePlaylist,
          onCancel: () => {
            setRequest(shellState, 'savePlaylistRequest', undefined);
          },
        }),
    },
  ];
}
