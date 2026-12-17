//! Core domain model shared by every other crate.
//!
//! This crate sits at the bottom of the dependency graph: it must never
//! depend on a transport, a provider or a host (`axum`, `tauri`, `reqwest`,
//! `utoipa`). Every type here is a plain, serializable data type — behaviour
//! (parsing, VFS access, application services) lives in higher layers.

pub mod action;
pub mod entry;
pub mod ids;
pub mod location;
pub mod menu;
mod search;
pub mod snapshot;
pub mod workspace;
pub mod workspace_command;

pub use action::{
    ActionContextRequirements, ActionDescriptor, ActionInvocationContext, ActionSource, KeyChord,
};
pub use entry::{
    ArchiveInfo, CloudProvider, EntryAvailability, EntryKind, EntryMetadata, EntrySummary,
    FOLDER_LINK_ICON_KEY, GitFileStatus, GitLogEntry, ImageDimensions, MediaMetadata,
    OwnershipInfo, PermissionsInfo,
};
pub use ids::{
    ActionId, EntryId, IdParseError, OperationId, PaneId, PluginId, ProviderId, TabId, WorkspaceId,
};
pub use location::{Location, LocationError};
pub use menu::{NativeMenu, NativeMenuItem, NativeMenuRole, NativeMenuSpec};
pub use search::{
    ConceptHierarchyScope, SEARCH_QUERY_SCHEMA_VERSION, SavedSearch, SearchConceptPredicate,
    SearchContentPredicate, SearchEntryKind, SearchMode, SearchNameMode, SearchNamePredicate,
    SearchQuery, SearchScope, SearchSemanticConceptSource, SearchSemanticPredicate,
    SemanticSearchScope, deserialize_hub_base_paths,
};
pub use snapshot::{DirectoryDelta, DirectorySnapshot, LoadingState};
pub use workspace::{
    CURRENT_WORKSPACE_SCHEMA_VERSION, ColumnConfiguration, DirectoryViewConfiguration,
    DirectoryViewMode, FolderThumbnailStyle, IconSize, MAX_NAVIGATION_HISTORY_LEN,
    NavigationHistory, OperationCentrePreferences, PHOTOS_ROW_HEIGHT_RANGE, PaneState,
    PersistedFilter, PhotosViewSettings, SPLIT_RATIO_RANGE, SortDescriptor, SortDirection,
    SplitAxis, TabState, Workspace, WorkspaceLayout, WorkspaceValidationError,
};
pub use workspace_command::{
    DirectoryViewPatch, NavigationMode, QuickFilterPatch, WorkspaceCommand,
};
