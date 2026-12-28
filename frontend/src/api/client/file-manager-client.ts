import type { OrganizerRequest, OrganizerResponse } from '../../models/watched-folders';
import type { AudioTagsClient } from './audio-tags-client';
import type { ConnectionClient } from './connection-client';
import type { DocumentPreviewClient } from './document-preview-client';
import type { EncryptedFolderClient } from './encrypted-folder-client';
import type { LanClient } from './lan-client';
import type { NotesClient } from './notes-client';
import type { OperationClient } from './operation-client';
import type { PhotosClient } from './photos-client';
import type { PluginClient } from './plugin-client';
import type { RecipeClient } from './recipe-client';
import type { RuleClient } from './rule-client';
import type { SemanticClient } from './semantic-client';
import type { SettingsBundleClient } from './settings-bundle-client';
import type { TerminalClient } from './terminal-client';
import type { ToolbarLayoutClient } from './toolbar-layout-client';
import type { VaultClient } from './vault-client';
import type { WindowHostClient } from './window-host-client';
import type { WorkspaceClient } from './workspace-client';

export type { AudioTagsClient } from './audio-tags-client';
export type {
  NativeFileDrop,
  NotImplementedError,
  OpenWithApplication,
  PluginPanelBounds,
  WindowChrome,
} from './client-types';
export type { ConnectionClient } from './connection-client';
export type { DocumentPreviewClient } from './document-preview-client';
export type { EncryptedFolderClient } from './encrypted-folder-client';
export type { LanClient } from './lan-client';
export type { NotesClient } from './notes-client';
export type { OperationClient } from './operation-client';
export type { PhotosClient } from './photos-client';
export type { PluginClient } from './plugin-client';
export type { RecipeClient } from './recipe-client';
export type { RuleClient } from './rule-client';
export type { SemanticClient } from './semantic-client';
export type { SettingsBundleClient } from './settings-bundle-client';
export type { TerminalAgentFilesClient, TerminalClient, TerminalEvent } from './terminal-client';
export type { ToolbarLayoutClient } from './toolbar-layout-client';
export type { VaultClient } from './vault-client';
export type { WindowHostClient } from './window-host-client';
export type { WorkspaceClient } from './workspace-client';

/**
 * The full transport-neutral file manager API (spec §12). Components must depend only on this
 * composite interface, never on `fetch`, `EventSource` or Tauri's `invoke` directly (spec §3 rule
 * 1).
 *
 * It is a **composite**: the capability sub-interfaces ({@link ConnectionClient},
 * {@link WorkspaceClient}, {@link OperationClient}, {@link SemanticClient}, {@link PluginClient})
 * partition the surface by domain so new callers import only the focused sub-interface they need,
 * rather than learning all 200+ methods. Adapters implement the composite: the HTTP and Tauri
 * adapters as one class each, the mock adapter by composing per-capability mock clients with
 * `delegateMethods` (`compose-clients.ts`). `createFileManagerClient` only selects the adapter.
 */
export interface FileManagerClient
  extends ConnectionClient,
    WorkspaceClient,
    OperationClient,
    SemanticClient,
    PluginClient,
    NotesClient,
    PhotosClient,
    ToolbarLayoutClient,
    EncryptedFolderClient,
    VaultClient,
    RecipeClient,
    RuleClient,
    AudioTagsClient,
    DocumentPreviewClient,
    SettingsBundleClient,
    LanClient {
  /** The host window (title, chrome, native menu, controls, full screen); see {@link WindowHostClient}. */
  readonly windowHost: WindowHostClient;
  /** The embedded terminal and its assistant; see {@link TerminalClient}. */
  readonly terminal: TerminalClient;
  manageWatchedFolders(request: OrganizerRequest): Promise<OrganizerResponse>;
}
