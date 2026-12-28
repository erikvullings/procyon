import type { ChecksumEntry, DuplicateGroup } from './checksum';
import type { ComparisonEntry } from './comparison';
import type { ConnectionStatus } from './connection';
import type { DiskUsageTree, ScanDiskUsageResult } from './disk-usage';
import type { EntrySummary } from './entry';
import type { ConnectionId, OperationId, PaneId, TabId, WorkspaceId } from './ids';
import type { Location } from './location';
import type { Operation, OperationProgress, OperationState } from './operation';
import type { PluginSummary } from './plugin';
import type { SearchExecutionMode } from './search';
import type { DirectoryDelta, DirectorySnapshot } from './snapshot';
import type { DirectoryViewConfiguration, WorkspaceLayout } from './workspace';

/** Shared tagged event envelope for backend-to-frontend events (spec §10). */
export interface EventEnvelope<T> {
  eventId: number;
  timestamp: string;
  workspaceId?: WorkspaceId;
  payload: T;
}

/** Conflict requiring an explicit request/response resolution. */
export interface OperationConflict {
  operationId: OperationId;
  conflictId: string;
  message: string;
  source: ConflictEntryMetadata;
  destination: ConflictEntryMetadata;
}

export interface ConflictEntryMetadata {
  name: string;
  size?: number;
  modifiedAt?: string;
  kind: 'file' | 'directory' | 'symlink';
}

/** User-visible notification delivered by the backend. */
export interface BackendNotification {
  id: string;
  level: 'info' | 'warning' | 'error';
  message: string;
  /** Stable code clients localise with `notificationText`. */
  code?: string;
  params?: Readonly<Record<string, string>>;
}

/** Typed payloads named by specification §10. */
export type BackendEventPayload =
  | { type: 'runtime.ready' }
  | { type: 'workspace.created'; revision: number }
  | { type: 'workspace.renamed'; revision: number; name: string }
  | { type: 'workspace.opened'; revision: number }
  | { type: 'workspace.closed'; revision: number }
  | { type: 'workspace.deleted'; revision: number }
  | { type: 'workspace.layoutChanged'; revision: number; layout: WorkspaceLayout }
  | {
      type: 'workspace.operationCentreChanged';
      revision: number;
      visible: boolean;
      height: number;
    }
  | { type: 'workspace.activePaneChanged'; revision: number; paneId: PaneId }
  | {
      type: 'workspace.tabAdded';
      revision: number;
      paneId: PaneId;
      tabId: TabId;
      location: Location;
    }
  | { type: 'workspace.tabClosed'; revision: number; paneId: PaneId; tabId: TabId }
  | { type: 'workspace.tabActivated'; revision: number; paneId: PaneId; tabId: TabId }
  | {
      type: 'workspace.tabNavigated';
      revision: number;
      paneId: PaneId;
      tabId: TabId;
      location: Location;
    }
  | {
      type: 'workspace.tabViewChanged';
      revision: number;
      paneId: PaneId;
      tabId: TabId;
      view: DirectoryViewConfiguration;
    }
  | { type: 'directory.snapshot'; snapshot: DirectorySnapshot }
  | { type: 'directory.delta'; paneId: string; delta: DirectoryDelta }
  /** A folder the directory tree watches has other subfolders than before. */
  | { type: 'directory.changed'; location: Location }
  | { type: 'operation.created'; operation: Operation }
  | { type: 'operation.progress'; operationId: OperationId; progress: OperationProgress }
  | { type: 'operation.stateChanged'; operationId: OperationId; state: OperationState }
  | ({ type: 'operation.conflict' } & OperationConflict)
  | { type: 'operation.completed'; operation: Operation }
  | {
      type: 'operation.failed';
      operationId: OperationId;
      code: string;
      message: string;
      details?: Readonly<Record<string, unknown>>;
    }
  | { type: 'plugin.changed'; plugin: PluginSummary }
  | { type: 'notification.created'; notification: BackendNotification }
  | {
      type: 'search.resultsBatch';
      isCancelled?: boolean;
      searchId: string;
      entries: EntrySummary[];
      isComplete: boolean;
      warningsCount: number;
      /** Entries the ignore rules kept out of the walk, once the search is complete. */
      skippedByIgnoreRules?: number;
      executionMode: SearchExecutionMode;
    }
  | {
      type: 'comparison.resultsBatch';
      comparisonId: string;
      entries: ComparisonEntry[];
      isComplete: boolean;
      warningsCount: number;
    }
  | {
      type: 'checksum.resultsBatch';
      jobId: string;
      entries: ChecksumEntry[];
      isComplete: boolean;
      isCancelled: boolean;
    }
  | {
      type: 'duplicates.resultsReady';
      scanId: string;
      groups: DuplicateGroup[];
      isCancelled: boolean;
      warningsCount: number;
    }
  | {
      type: 'archive.scanProgress';
      /** Which pass; cancelling the operation of this id stops it. */
      scanId: string;
      location: Location;
      bytesRead: number;
      totalBytes: number;
      done: boolean;
    }
  | {
      type: 'encryptedFolder.locked';
      /** The `vault://` location that stopped working. */
      location: Location;
      /** The folder holding the vault. */
      folder: Location;
    }
  | {
      type: 'diskUsage.progress';
      scanId: string;
      tree: DiskUsageTree;
      unreadableEntries: number;
      unreadable: NonNullable<ScanDiskUsageResult['unreadable']>;
      scannedEntries: number;
      cleanupCandidates?: NonNullable<ScanDiskUsageResult['cleanupCandidates']>;
      sharedExtentsMeasured?: boolean;
      isComplete: boolean;
    }
  | {
      type: 'diskUsage.failed';
      scanId: string;
      code: string;
      message: string;
      details?: unknown;
    }
  | {
      type: 'diskUsage.finalizing';
      scanId: string;
      scannedEntries: number;
    }
  | {
      type: 'semantic.ingestionProgress';
      jobId: string;
      stage: string;
      completed: number;
      total: number;
      errors: number;
    }
  | {
      type: 'semantic.coverageChanged';
      libraryId: string;
      rootId: string;
      eligible: number;
      indexed: number;
      stale: number;
      available: boolean;
    }
  | { type: 'connection.created'; connectionId: ConnectionId }
  | { type: 'connection.updated'; connectionId: ConnectionId }
  | { type: 'connection.statusChanged'; connectionId: ConnectionId; status: ConnectionStatus }
  | {
      type: 'connection.sshPrompt';
      connectionId: ConnectionId;
      promptId: string;
      name: string;
      instructions: string;
      prompts: readonly { readonly text: string; readonly echo: boolean }[];
    }
  | { type: 'connection.sshPromptClosed'; promptId: string }
  | { type: 'connection.deleted'; connectionId: ConnectionId };

/** A backend event delivered identically over SSE and Tauri. */
export type BackendEvent = EventEnvelope<BackendEventPayload>;

/** Stops a {@link import('../api/client/file-manager-client').FileManagerClient.subscribe} listener from receiving further events. */
export type Unsubscribe = () => void;
