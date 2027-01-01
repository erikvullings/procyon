import { CHANGE_ATTRIBUTES_ACTION_ID } from '../features/attributes/attribute-form';
import { AUDIO_TAGS_ACTION_ID } from '../features/audio-tags/tag-form';
import { RULES_ACTION_ID } from '../features/automation-rules/rule-form';
import { COMPRESS_COMICS_ACTION_ID } from '../features/comic-compression/comic-compression';
import { FAVICON_ACTION_ID } from '../features/favicon/favicon-controller';
import {
  COMPARE_BY_CONTENT_ACTION_ID,
  COMPARE_FILES_ACTION_ID,
  COMPARE_FILES_SHORTCUT,
  RESOLVE_CONFLICTS_ACTION_ID,
} from '../features/file-diff/file-diff-actions';
import { CONVERT_GEO_ACTION_ID } from '../features/geo/convert-geo-actions';
import { MINIFY_GEO_ACTION_ID } from '../features/geo/minify-geo-actions';
import {
  GIT_COMMIT_ACTION_ID,
  GIT_COMPARE_HEAD_ACTION_ID,
  GIT_DISCARD_ACTION_ID,
  GIT_HISTORY_ACTION_ID,
  GIT_STAGE_ACTION_ID,
  GIT_UNSTAGE_ACTION_ID,
} from '../features/git/git-actions';
import {
  IMAGE_BATCH_ACTION_ID,
  IMAGE_PRESET_ACTION_PREFIX,
} from '../features/image-batch/image-batch-form';
import { SHOW_ON_MAP_ACTION_ID } from '../features/image-map/image-map-actions';
import { EDIT_IMAGE_METADATA_ACTION_ID } from '../features/image-metadata/image-metadata-edit';
import { LAN_TRANSFER_ACTION_ID } from '../features/lan-transfer/lan-offers';
import {
  QUICK_CAPTURE_ACTION_ID,
  SAVE_TERMINAL_NOTE_ACTION_ID,
  SET_UP_NOTES_ACTION_ID,
  TODAYS_NOTE_ACTION_ID,
} from '../features/notes/notes-actions';
import { PDF_TOOLS_ACTION_ID } from '../features/pdf-tools/pdf-tools-form';
import {
  ANNOTATE_PHOTOS_ACTION_ID,
  CLEAN_UP_SIDECARS_ACTION_ID,
  WRITE_BACK_PHOTOS_ACTION_ID,
} from '../features/photos/photo-actions';
import {
  COMPARE_SNAPSHOT_ACTION_ID,
  FIND_BROKEN_LINKS_ACTION_ID,
  FIND_MUSIC_DUPLICATES_ACTION_ID,
  MEDIA_QUEUE_ACTIONS,
  OPEN_LINK_AT_CURSOR_ACTION_ID,
  PLAYER_CLIENT_ACTIONS,
  REVEAL_LINK_AT_CURSOR_ACTION_ID,
  SAVE_PLAYLIST_ACTION_ID,
  SAVE_SNAPSHOT_ACTION_ID,
} from '../features/player/player-actions';
import {
  PREVIOUS_VERSIONS_ACTION_ID,
  PREVIOUS_VERSIONS_SHORTCUT,
} from '../features/previous-versions/previous-versions-actions';
import { RECIPES_ACTION_ID } from '../features/recipes/recipe-form';
import { JSONL_INDEX_ACTION_ID } from '../features/semantic/jsonl-index';
import { SKOS_IMPORT_ACTION_ID } from '../features/semantic/skos-import';
import { SETTINGS_TRANSFER_ACTION_ID } from '../features/settings-transfer/transfer-form';
import { SHARE_ACTION_ID } from '../features/share/share-options';
import { COMBINE_FILES_ACTION_ID, SPLIT_FILE_ACTION_ID } from '../features/split/split-actions';
import { SYNC_PROFILES_ACTION_ID } from '../features/sync-profiles/sync-profile-actions';
import { actionTitle, t } from '../i18n';
import type { ActionDescriptor } from '../models';
import { capabilities } from './capabilities';
import { environment, ui } from './panels';
/** Sets up the actionsWiring feature wiring and returns its functions. */
import { activeEditorOf } from './shell-helpers';
import type { ShellState } from './shell-state';

export function createActionsWiring(shellState: ShellState) {
  function favouriteActions(): readonly ActionDescriptor[] {
    const favourites = ui(shellState).currentSettings?.favouriteLocations ?? [];
    return [
      {
        id: 'core.favourites',
        title: t('action', 'openFavourites'),
        description: t('action', 'showSavedLocations'),
        category: 'navigation',
        defaultShortcuts: [{ key: 'h', ctrl: true, shift: true }],
        contextRequirements: {},
        source: { kind: 'core' },
      },
      ...favourites.map((favourite, index) => ({
        id: `core.favourite.${index}`,
        title: t('action', 'openFavourite', { name: favourite.label }),
        description: favourite.location.uri,
        category: 'navigation',
        // TC-style quick-switch-to-saved-location: Ctrl/Cmd+1..9 for the first nine favourites
        // (task 0129's Alt+F1/Alt+F2 "switch panel to a different drive" row — fm has no drive
        // concept, but jumping to a saved favourite location is the closest equivalent).
        defaultShortcuts: index < 9 ? [{ key: String(index + 1), ctrl: true }] : [],
        contextRequirements: {},
        source: { kind: 'core' as const },
      })),
    ];
  }

  function mediaQueueActions(): readonly ActionDescriptor[] {
    const descriptor = (
      id: string,
      title: string,
      contextRequirements: ActionDescriptor['contextRequirements'],
      description?: string,
    ): ActionDescriptor => ({
      id,
      title,
      ...(description === undefined ? {} : { description }),
      category: 'tools',
      defaultShortcuts: [],
      contextRequirements,
      source: { kind: 'core' },
    });
    return [
      ...MEDIA_QUEUE_ACTIONS.map(({ id, title }) =>
        descriptor(id, t('player', title), { requiresSelection: true }),
      ),
      descriptor(SAVE_PLAYLIST_ACTION_ID, t('playlistExport', 'action'), {}),
      descriptor(EDIT_IMAGE_METADATA_ACTION_ID, t('imageEdit', 'action'), {
        requiresSelection: true,
      }),
      descriptor(COMPRESS_COMICS_ACTION_ID, t('comicCompression', 'action'), {
        requiresSelection: true,
      }),
      descriptor(CHANGE_ATTRIBUTES_ACTION_ID, t('attributes', 'action'), {
        requiresSelection: true,
      }),
      descriptor(
        SHOW_ON_MAP_ACTION_ID,
        t('imageMap', 'action'),
        {},
        t('imageMap', 'actionDescription'),
      ),
      {
        // Shift+F2 is taken by core.compareDirectories (Total Commander's own binding) and
        // Ctrl+F1..F7 by view/sort; Alt+Shift+F2 is the closest free Shift+F2-family chord.
        ...descriptor(COMPARE_FILES_ACTION_ID, t('fileDiff', 'compareAction'), {
          requiresSelection: true,
        }),
        defaultShortcuts: [COMPARE_FILES_SHORTCUT],
      },
      descriptor(RESOLVE_CONFLICTS_ACTION_ID, t('fileDiff', 'resolveAction'), {
        requiresSelection: true,
      }),
      {
        // Without a selection it looks up the folder shown, to browse it as it was.
        ...descriptor(PREVIOUS_VERSIONS_ACTION_ID, t('previousVersions', 'action'), {}),
        defaultShortcuts: [PREVIOUS_VERSIONS_SHORTCUT],
      },
      descriptor(SHARE_ACTION_ID, t('share', 'action'), {}),
      descriptor(GIT_COMPARE_HEAD_ACTION_ID, t('gitFiles', 'compareHead'), {
        requiresSelection: true,
      }),
      descriptor(GIT_HISTORY_ACTION_ID, t('gitFiles', 'history'), { requiresSelection: true }),
      descriptor(GIT_STAGE_ACTION_ID, t('gitFiles', 'stage'), { requiresSelection: true }),
      descriptor(GIT_UNSTAGE_ACTION_ID, t('gitFiles', 'unstage'), { requiresSelection: true }),
      descriptor(GIT_COMMIT_ACTION_ID, t('gitFiles', 'commitAction'), {}),
      descriptor(GIT_DISCARD_ACTION_ID, t('gitFiles', 'discardAction'), {
        requiresSelection: true,
      }),
      descriptor(COMPARE_BY_CONTENT_ACTION_ID, t('fileDiff', 'compareByContentAction'), {}),
      descriptor(SYNC_PROFILES_ACTION_ID, t('syncProfiles', 'action'), {}),
      descriptor(SPLIT_FILE_ACTION_ID, t('splitCombine', 'splitAction'), {
        requiresSelection: true,
      }),
      descriptor(COMBINE_FILES_ACTION_ID, t('splitCombine', 'combineAction'), {
        requiresSelection: true,
      }),
      ...(capabilities(shellState).themesAvailable
        ? [
            descriptor(JSONL_INDEX_ACTION_ID, t('jsonlIndex', 'action'), {
              requiresSelection: true,
            }),
            descriptor(SKOS_IMPORT_ACTION_ID, t('semanticVocabulary', 'importFileAction'), {
              requiresSelection: true,
            }),
          ]
        : []),
      descriptor(RULES_ACTION_ID, t('rules', 'action'), {}),
      descriptor(RECIPES_ACTION_ID, t('recipes', 'action'), {}),
      descriptor(SETTINGS_TRANSFER_ACTION_ID, t('settingsTransfer', 'action'), {}),
      // A browser cannot listen on the network, so the hosted web app does not offer this.
      ...(ui(shellState).runtimeKind === 'http'
        ? []
        : [descriptor(LAN_TRANSFER_ACTION_ID, t('lanTransfer', 'action'), {})]),
      descriptor(AUDIO_TAGS_ACTION_ID, t('audioTags', 'action'), { requiresSelection: true }),
      descriptor(PDF_TOOLS_ACTION_ID, t('pdfTools', 'action'), { requiresSelection: true }),
      descriptor(IMAGE_BATCH_ACTION_ID, t('imageBatch', 'action'), { requiresSelection: true }),
      ...(ui(shellState).currentSettings?.imagePresets ?? []).map((preset) =>
        descriptor(
          `${IMAGE_PRESET_ACTION_PREFIX}${preset.name}`,
          t('imageBatch', 'presetAction', { name: preset.name }),
          { requiresSelection: true },
        ),
      ),
      descriptor(FAVICON_ACTION_ID, t('favicon', 'action'), { requiresSelection: true }),
      descriptor(CONVERT_GEO_ACTION_ID, t('geoConvert', 'action'), { requiresSelection: true }),
      descriptor(MINIFY_GEO_ACTION_ID, t('geoMinify', 'action'), { requiresSelection: true }),
    ];
  }

  function localisedRegisteredActions(): readonly ActionDescriptor[] {
    return environment(shellState).registeredActions.map((action) => ({
      ...action,
      title: actionTitle(action.id, action.title),
    }));
  }

  function keybindingActions(): readonly ActionDescriptor[] {
    const actions = localisedRegisteredActions();
    if (actions.some((action) => action.id === 'core.showShortcutsHelp')) return actions;
    return [
      ...actions,
      {
        id: 'core.showShortcutsHelp',
        title: t('keybindingsHelp', 'title'),
        category: 'navigation',
        defaultShortcuts: [{ key: 'F1' }],
        contextRequirements: {},
        source: { kind: 'core' },
      },
    ];
  }

  function clientOnlyActions(): readonly ActionDescriptor[] {
    const currentWorkspace = ui(shellState).workspace;
    const hasQueue = (shellState.appState?.player.queue.length ?? 0) > 0;
    const editorOpen =
      currentWorkspace !== undefined &&
      activeEditorOf(currentWorkspace, shellState.editorByTab, currentWorkspace.activePaneId) !==
        undefined;
    return [
      ...(editorOpen
        ? [
            {
              id: OPEN_LINK_AT_CURSOR_ACTION_ID,
              title: t('editorLinks', 'openAtCursor'),
              category: 'tools',
              defaultShortcuts: [],
              contextRequirements: {},
              source: { kind: 'core' as const },
            },
            {
              id: REVEAL_LINK_AT_CURSOR_ACTION_ID,
              title: t('editorLinks', 'revealAtCursor'),
              category: 'tools',
              defaultShortcuts: [],
              contextRequirements: {},
              source: { kind: 'core' as const },
            },
          ]
        : []),
      ...mediaQueueActions(),
      {
        id: SAVE_SNAPSHOT_ACTION_ID,
        title: t('snapshots', 'saveAction'),
        category: 'tools',
        defaultShortcuts: [],
        contextRequirements: {},
        source: { kind: 'core' as const },
      },
      {
        id: COMPARE_SNAPSHOT_ACTION_ID,
        title: t('snapshots', 'compareAction'),
        category: 'tools',
        defaultShortcuts: [],
        contextRequirements: {},
        source: { kind: 'core' as const },
      },
      {
        id: ANNOTATE_PHOTOS_ACTION_ID,
        title: t('photoAnnotation', 'action'),
        category: 'tools',
        defaultShortcuts: [],
        contextRequirements: {},
        source: { kind: 'core' as const },
      },
      {
        id: WRITE_BACK_PHOTOS_ACTION_ID,
        title: t('photoWriteBack', 'action'),
        category: 'tools',
        defaultShortcuts: [],
        contextRequirements: { requiresSelection: true },
        source: { kind: 'core' as const },
      },
      {
        id: CLEAN_UP_SIDECARS_ACTION_ID,
        title: t('photoAnnotation', 'orphansAction'),
        category: 'tools',
        defaultShortcuts: [],
        contextRequirements: {},
        source: { kind: 'core' as const },
      },
      {
        id: FIND_BROKEN_LINKS_ACTION_ID,
        title: t('linkDoctor', 'action'),
        category: 'tools',
        defaultShortcuts: [],
        contextRequirements: {},
        source: { kind: 'core' as const },
      },
      {
        id: FIND_MUSIC_DUPLICATES_ACTION_ID,
        title: t('musicDuplicates', 'action'),
        category: 'tools',
        defaultShortcuts: [],
        contextRequirements: {},
        source: { kind: 'core' as const },
      },
      {
        id: TODAYS_NOTE_ACTION_ID,
        title: t('notes', 'actionToday'),
        category: 'tools',
        defaultShortcuts: [{ key: 'D', ctrl: true, shift: true }],
        contextRequirements: {},
        source: { kind: 'core' as const },
      },
      {
        id: QUICK_CAPTURE_ACTION_ID,
        title: t('notes', 'actionCapture'),
        category: 'tools',
        defaultShortcuts: [],
        contextRequirements: {},
        source: { kind: 'core' as const },
      },
      {
        id: SET_UP_NOTES_ACTION_ID,
        title: t('notes', 'actionSetUp'),
        category: 'tools',
        defaultShortcuts: [],
        contextRequirements: {},
        source: { kind: 'core' as const },
      },
      ...(ui(shellState).runtimeKind === 'tauri'
        ? [
            {
              id: SAVE_TERMINAL_NOTE_ACTION_ID,
              title: t('notes', 'actionSaveTerminal'),
              category: 'tools',
              defaultShortcuts: [],
              contextRequirements: {},
              source: { kind: 'core' as const },
            },
          ]
        : []),
      ...(hasQueue
        ? PLAYER_CLIENT_ACTIONS.map(({ id, title }) => ({
            id,
            title: t('player', title),
            category: 'tools',
            defaultShortcuts: [],
            contextRequirements: {},
            source: { kind: 'core' as const },
          }))
        : []),
      {
        id: 'client.toggleDirectoryTree',
        title: t('tree', 'toggleSidebar'),
        description: t('tree', 'directoryTree'),
        category: 'navigation',
        defaultShortcuts: [{ key: 'F10', alt: true }],
        contextRequirements: {},
        source: { kind: 'core' },
      },
      {
        id: 'client.toggleOperationCentre',
        title:
          currentWorkspace?.operationCentre.visible === true
            ? t('shell', 'hideOperationCentre')
            : t('shell', 'showOperationCentre'),
        description: t('shell', 'operationCentreDescription'),
        category: 'navigation',
        defaultShortcuts: [{ key: 'z', alt: true }],
        contextRequirements: {},
        source: { kind: 'core' },
      },
      {
        id: 'client.openSettings',
        title: t('shell', 'settings'),
        description: t('menu', 'preferences'),
        category: 'tools',
        defaultShortcuts: [],
        contextRequirements: {},
        source: { kind: 'core' },
      },
      {
        id: 'client.tools',
        title: t('tools', 'tabTitle'),
        description: t('tools', 'description'),
        category: 'tools',
        defaultShortcuts: [],
        contextRequirements: {},
        source: { kind: 'core' },
      },
      {
        id: 'client.notes',
        title: t('notes', 'viewTitle'),
        description: t('notes', 'viewDescription'),
        category: 'tools',
        defaultShortcuts: [],
        contextRequirements: {},
        source: { kind: 'core' },
      },
      {
        id: 'client.generatePassword',
        title: t('tools', 'generatePassword'),
        description: t('tools', 'generatePasswordDescription'),
        category: 'tools',
        defaultShortcuts: [],
        contextRequirements: {},
        source: { kind: 'core' },
      },
      {
        id: 'client.openVault',
        title: t('vault', 'action'),
        description: t('vault', 'description'),
        category: 'tools',
        defaultShortcuts: [],
        contextRequirements: {},
        source: { kind: 'core' },
      },
      {
        id: 'client.openEncryptedFolder',
        title: t('encryptedFolder', 'action'),
        description: t('encryptedFolder', 'description'),
        category: 'tools',
        defaultShortcuts: [],
        contextRequirements: {},
        source: { kind: 'core' },
      },
      {
        id: 'client.diskUsage',
        title: t('diskUsage', 'tabTitle'),
        description: t('diskUsage', 'description'),
        category: 'tools',
        defaultShortcuts: [{ key: 'l', ctrl: true, shift: true }],
        contextRequirements: {},
        source: { kind: 'core' },
      },
      ...(capabilities(shellState).knowledgeSearchAvailable
        ? [
            {
              id: 'client.searchKnowledge',
              title: t('knowledgeSearch', 'openTitle'),
              description: t('knowledgeSearch', 'openDescription'),
              category: 'tools',
              defaultShortcuts: [{ key: 'k', ctrl: true, shift: true }],
              contextRequirements: {},
              source: { kind: 'core' as const },
            },
          ]
        : []),
      ...(capabilities(shellState).themesAvailable
        ? [
            {
              id: 'client.exploreThemes',
              title: t('themes', 'openTitle'),
              description: t('themes', 'openDescription'),
              category: 'tools',
              defaultShortcuts: [],
              contextRequirements: {
                featureAvailable: capabilities(shellState).themesWorkspaceIndexed,
              },
              source: { kind: 'core' as const },
            },
          ]
        : []),
      {
        id: 'client.clusterPhotos',
        title: t('photoCluster', 'openTitle'),
        description: t('photoCluster', 'openDescription'),
        category: 'tools',
        defaultShortcuts: [],
        contextRequirements: {},
        source: { kind: 'core' as const },
      },
      {
        id: 'client.chat',
        title: t('chat', 'title'),
        description: t('chat', 'openDescription'),
        category: 'tools',
        defaultShortcuts: [{ key: 'a', ctrl: true, shift: true }],
        contextRequirements: {},
        source: { kind: 'core' as const },
      },
      {
        id: 'client.imageGeneration',
        // Named as a task: the model that answers is not the model that chats.
        title: t('image', 'actionTitle'),
        description: t('image', 'openDescription'),
        category: 'tools',
        defaultShortcuts: [],
        // Without a model of its own the pane can only say so, so the command stays unavailable (0325).
        contextRequirements: {
          featureAvailable: capabilities(shellState).imageGenerationAvailable,
        },
        source: { kind: 'core' as const },
      },
      // Ask opens the knowledge search, whose search works without a language model; only its
      // generated answers need one, so the command follows the search, not the model.
      ...(capabilities(shellState).knowledgeSearchAvailable
        ? [
            {
              id: 'client.semanticAssistant',
              title: t('ragAsk', 'title'),
              description: t('ragAsk', 'openAssistant'),
              category: 'tools',
              defaultShortcuts: [{ key: 'f', ctrl: true, shift: true }],
              contextRequirements: {},
              source: { kind: 'core' as const },
            },
          ]
        : []),
    ];
  }

  /** Every command the toolbar and sidebar can place: the palette's commands, minus favourites. */
  function placeableCommands(): readonly ActionDescriptor[] {
    return [...keybindingActions(), ...clientOnlyActions()];
  }

  function actionsWithFavourites(): readonly ActionDescriptor[] {
    // `keybindingActions` (not the raw catalogue): the F1 help fallback the function-key bar
    // advertises must also be dispatchable and searchable when a host's catalogue omits it.
    return [...keybindingActions(), ...clientOnlyActions(), ...favouriteActions()];
  }

  return {
    favouriteActions,
    mediaQueueActions,
    localisedRegisteredActions,
    keybindingActions,
    clientOnlyActions,
    placeableCommands,
    actionsWithFavourites,
  };
}
