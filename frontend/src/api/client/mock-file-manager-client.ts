import type { BackendEvent, Operation, OperationId } from '../../models';
import {
  readToolbarLayout,
  TOOLBAR_LAYOUT_VERSION,
  type ToolbarLayout,
} from '../../models/toolbar-layout';
import type {
  OrganizerRequest,
  OrganizerResponse,
  WatchedFolder,
} from '../../models/watched-folders';
import { delegateMethods } from './compose-clients';
import type {
  AudioTagsClient,
  ConnectionClient,
  DocumentPreviewClient,
  EncryptedFolderClient,
  FileManagerClient,
  LanClient,
  NotesClient,
  OperationClient,
  PhotosClient,
  PluginClient,
  RecipeClient,
  RuleClient,
  SemanticClient,
  SettingsBundleClient,
  VaultClient,
  WorkspaceClient,
} from './file-manager-client';
import { MockAudioTagsClient } from './mock-audio-tags-client';
import { MockConnectionClient } from './mock-connection-client';
import { MockContext } from './mock-context';
import { MockDocumentPreviewClient } from './mock-document-preview-client';
import { MockEncryptedFolderClient } from './mock-encrypted-folder-client';
import { MockLanClient } from './mock-lan-client';
import { MockNotesClient } from './mock-notes-client';
import { MockOperationClient } from './mock-operation-client';
import { MockPhotosClient } from './mock-photos-client';
import { MockPluginClient } from './mock-plugin-client';
import { MockRecipeClient } from './mock-recipe-client';
import { MockRuleClient } from './mock-rule-client';
import { MockSemanticClient } from './mock-semantic-client';
import { MockSettingsBundleClient } from './mock-settings-bundle-client';
import { directories, type MockFileManagerClientOptions } from './mock-shared';
import { MockTerminalClient } from './mock-terminal-client';
import { MockVaultClient } from './mock-vault-client';
import { MockWindowHost } from './mock-window-host';
import { MockWorkspaceClient } from './mock-workspace-client';

export type {
  MockClientMethod,
  MockFileManagerClientOptions,
  MockSemanticLifecycle,
} from './mock-shared';
export { MockClientError } from './mock-shared';

/**
 * The composite's capability surface is the sub-clients' (declared here so it type-checks as a
 * {@link FileManagerClient}); `delegateMethods` below supplies the runtime forwarders. Only
 * what the composite itself owns (toolbar layout, watched folders, event scripting) is written out.
 */
export interface MockFileManagerClient
  extends ConnectionClient,
    WorkspaceClient,
    OperationClient,
    SemanticClient,
    PluginClient,
    NotesClient,
    PhotosClient,
    EncryptedFolderClient,
    VaultClient,
    RecipeClient,
    AudioTagsClient,
    DocumentPreviewClient,
    LanClient,
    SettingsBundleClient,
    RuleClient {}

export class MockFileManagerClient implements FileManagerClient {
  private readonly ctx: MockContext;
  private readonly connectionClient: MockConnectionClient;
  private readonly workspaceClient: MockWorkspaceClient;
  private readonly operationClient: MockOperationClient;
  private readonly semanticClient: MockSemanticClient;
  private readonly pluginClient: MockPluginClient;
  /** Read by name through `delegateMethods`, hence not `private`. */
  protected readonly photosClient: MockPhotosClient;
  /** Read by name through `delegateMethods`, hence not `private`. */
  protected readonly notesClient: MockNotesClient;
  protected readonly vaultClient = new MockVaultClient();
  protected readonly recipeClient = new MockRecipeClient();
  /** Read by name through `delegateMethods`, hence not `private`. */
  protected readonly audioTagsClient = new MockAudioTagsClient();
  /** Read by name through `delegateMethods`, hence not `private`. */
  protected readonly documentPreviewClient = new MockDocumentPreviewClient();
  /** Read by name through `delegateMethods`, hence not `private`. */
  protected readonly settingsBundleClient = new MockSettingsBundleClient();
  protected readonly ruleClient = new MockRuleClient();
  /** Read by name through `delegateMethods`, hence not `private`. */
  protected readonly lanClient = new MockLanClient();
  protected readonly encryptedFolderClient = new MockEncryptedFolderClient();
  private toolbarLayout: ToolbarLayout | undefined;
  readonly windowHost = new MockWindowHost();
  readonly terminal = new MockTerminalClient();
  constructor(options?: MockFileManagerClientOptions) {
    this.ctx = new MockContext(options);
    this.connectionClient = new MockConnectionClient(this.ctx);
    this.workspaceClient = new MockWorkspaceClient(this.ctx);
    this.operationClient = new MockOperationClient(this.ctx);
    this.semanticClient = new MockSemanticClient(this.ctx);
    this.pluginClient = new MockPluginClient(this.ctx);
    this.notesClient = new MockNotesClient(this.ctx);
    this.photosClient = new MockPhotosClient(this.ctx);
    this.ctx.connectionClient = this.connectionClient;
    this.ctx.workspaceClient = this.workspaceClient;
    this.ctx.operationClient = this.operationClient;
    this.ctx.semanticClient = this.semanticClient;
    this.ctx.pluginClient = this.pluginClient;
  }
  get connection() {
    return this.ctx.connection;
  }
  get supportsAppUpdates(): boolean {
    return this.ctx.supportsAppUpdates;
  }
  get supportsAppDataRemoval(): boolean {
    return this.ctx.supportsAppDataRemoval;
  }
  getToolbarLayout(_signal?: AbortSignal): Promise<ToolbarLayout | undefined> {
    return Promise.resolve(this.toolbarLayout);
  }

  saveToolbarLayout(layout: ToolbarLayout, _signal?: AbortSignal): Promise<ToolbarLayout> {
    this.toolbarLayout = readToolbarLayout({
      version: TOOLBAR_LAYOUT_VERSION,
      items: layout.items,
      sidebar: layout.sidebar,
    }).layout;
    return Promise.resolve(this.toolbarLayout);
  }

  resetToolbarLayout(_signal?: AbortSignal): Promise<void> {
    this.toolbarLayout = undefined;
    return Promise.resolve();
  }

  private readonly watchedFolders = new Map<string, WatchedFolder>();
  private readonly filingPreviews = new Map<string, OrganizerResponse['preview']>();
  private filingPreviewSequence = 0;

  async manageWatchedFolders(request: OrganizerRequest): Promise<OrganizerResponse> {
    if (request.action === 'save') {
      const existing = this.watchedFolders.get(request.root.uri);
      this.watchedFolders.set(request.root.uri, {
        root: request.root,
        delayHours: request.delayHours,
        paused: request.paused,
        rules: request.rules,
        classification: request.classification ??
          existing?.classification ?? {
            destinations: [],
            useEmbeddings: false,
            allowCloud: false,
          },
        needsReview: [],
        existingFolders: (directories[request.root.uri] ?? [])
          .filter((entry) => entry.kind === 'directory')
          .map((entry) => entry.name),
        pending: [
          ...(existing?.pending ?? []),
          ...request.approved.map((assignment) => ({
            assignment,
            dueAt: new Date(Date.now() + request.delayHours * 3_600_000).toISOString(),
          })),
        ],
      });
    }
    if (request.action === 'remove') this.watchedFolders.delete(request.root.uri);
    const folders = [...this.watchedFolders.values()];
    if (request.action === 'preview') {
      const jobId = `mock-cleanup-${++this.filingPreviewSequence}`;
      const moves = (directories[request.root.uri] ?? [])
        .filter((entry) => entry.kind === 'file' && !entry.hidden)
        .map((entry) => ({
          folder: entry.name.endsWith('.pdf') ? 'PDFs' : 'Other files',
          source: {
            providerId: request.root.providerId,
            uri: `${request.root.uri.replace(/\/$/, '')}/${encodeURIComponent(entry.name)}`,
          },
        }));
      this.filingPreviews.set(jobId, {
        moves,
        destinations: [...new Set(moves.map((move) => move.folder))].map((folder) => ({
          folder,
          description: folder === 'PDFs' ? 'PDF documents' : 'Other documents',
        })),
        existingFolders: (directories[request.root.uri] ?? [])
          .filter((entry) => entry.kind === 'directory')
          .map((entry) => entry.name),
        unmatched: [],
        unprocessed: [],
      });
      return { folders, jobId };
    }
    if (request.action === 'collect') {
      const preview = this.filingPreviews.get(request.jobId) ?? null;
      this.filingPreviews.delete(request.jobId);
      return { folders, preview };
    }
    if (request.action === 'cancel') this.filingPreviews.delete(request.jobId);
    return { folders };
  }

  getOperation(operationId: OperationId): Operation | undefined {
    return this.ctx.getOperation(operationId);
  }
  scriptEvents(events: readonly BackendEvent[]): void {
    this.ctx.scriptEvents(events);
  }
  emitNextEvent(): boolean {
    return this.ctx.emitNextEvent();
  }
  emit(event: BackendEvent): void {
    this.ctx.emit(event);
  }
  emitResynchronise(): void {
    this.ctx.emitResynchronise();
  }
}

delegateMethods(MockFileManagerClient, {
  connectionClient: MockConnectionClient,
  workspaceClient: MockWorkspaceClient,
  operationClient: MockOperationClient,
  semanticClient: MockSemanticClient,
  pluginClient: MockPluginClient,
  notesClient: MockNotesClient,
  vaultClient: MockVaultClient,
  recipeClient: MockRecipeClient,
  audioTagsClient: MockAudioTagsClient,
  documentPreviewClient: MockDocumentPreviewClient,
  settingsBundleClient: MockSettingsBundleClient,
  ruleClient: MockRuleClient,
  lanClient: MockLanClient,
  encryptedFolderClient: MockEncryptedFolderClient,
  photosClient: MockPhotosClient,
});
