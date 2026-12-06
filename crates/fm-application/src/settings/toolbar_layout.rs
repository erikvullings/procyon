//! The window toolbar's layout: an ordered list of action ids, separators and label modes, kept as
//! one versioned sidecar document, `toolbar-layout/toolbar-layout.json`, under the settings data
//! root. The frontend owns the default layout; this store holds only what the user has changed, so
//! a missing file means the shipped toolbar. A document written by a newer build is never
//! overwritten: the service then opens read-only.

use std::collections::HashSet;
use std::fs;
use std::sync::Mutex;

use fm_settings::{SettingsStore, VersionedDocument};
use fm_transport_dto::{ToolbarLabelModeDto, ToolbarLayoutItemDto};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::error::ApplicationError;

const DOCUMENT_SCHEMA_VERSION: u32 = 1;
const STORE_DIRECTORY: &str = "toolbar-layout";
/// Most entries a toolbar can hold; far above what fits, so only corrupt input reaches it.
const MAX_ITEMS: usize = 96;
/// Most sidebar entries a layout can hold.
const MAX_SIDEBAR_ENTRIES: usize = 64;
const MAX_ACTION_ID_CHARS: usize = 128;
const MAX_LOCATION_URI_CHARS: usize = 2_048;

/// Failure of a toolbar-layout operation.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub(crate) enum ToolbarLayoutError {
    /// The layout violates a bounded contract.
    #[error("invalid toolbar layout: {0}")]
    Invalid(&'static str),
    /// The layout could not be read or written.
    #[error("toolbar layout could not be saved")]
    Persistence,
}

impl From<ToolbarLayoutError> for ApplicationError {
    fn from(error: ToolbarLayoutError) -> Self {
        match error {
            ToolbarLayoutError::Invalid(message) => Self::InvalidRequest(message.to_owned()),
            ToolbarLayoutError::Persistence => Self::Internal,
        }
    }
}

/// How a button shows its action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum ToolbarLabelMode {
    Icon,
    IconText,
}

/// One toolbar entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum ToolbarLayoutItem {
    Action {
        #[serde(rename = "actionId")]
        action_id: String,
        labels: ToolbarLabelMode,
    },
    Separator,
    /// Everything after this marker moves into the toolbar's overflow menu.
    Overflow,
}

impl From<ToolbarLabelMode> for ToolbarLabelModeDto {
    fn from(mode: ToolbarLabelMode) -> Self {
        match mode {
            ToolbarLabelMode::Icon => Self::Icon,
            ToolbarLabelMode::IconText => Self::IconText,
        }
    }
}

impl From<ToolbarLabelModeDto> for ToolbarLabelMode {
    fn from(mode: ToolbarLabelModeDto) -> Self {
        match mode {
            ToolbarLabelModeDto::Icon => Self::Icon,
            ToolbarLabelModeDto::IconText => Self::IconText,
        }
    }
}

impl From<ToolbarLayoutItem> for ToolbarLayoutItemDto {
    fn from(item: ToolbarLayoutItem) -> Self {
        match item {
            ToolbarLayoutItem::Action { action_id, labels } => Self::Action {
                action_id,
                labels: labels.into(),
            },
            ToolbarLayoutItem::Separator => Self::Separator,
            ToolbarLayoutItem::Overflow => Self::Overflow,
        }
    }
}

impl From<ToolbarLayoutItemDto> for ToolbarLayoutItem {
    fn from(item: ToolbarLayoutItemDto) -> Self {
        match item {
            ToolbarLayoutItemDto::Action { action_id, labels } => Self::Action {
                action_id,
                labels: labels.into(),
            },
            ToolbarLayoutItemDto::Separator => Self::Separator,
            ToolbarLayoutItemDto::Overflow => Self::Overflow,
        }
    }
}

/// One sidebar entry: a registered command, a favourite location named by its URI, or a separator
/// between two groups of them.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum ToolbarSidebarEntry {
    Action {
        #[serde(rename = "actionId")]
        action_id: String,
    },
    Favourite {
        #[serde(rename = "locationUri")]
        location_uri: String,
    },
    /// A rule between two groups. Any number may be listed, so it is exempt from the check for an
    /// entry listed twice.
    Separator,
}

impl From<ToolbarSidebarEntry> for fm_transport_dto::ToolbarSidebarEntryDto {
    fn from(entry: ToolbarSidebarEntry) -> Self {
        match entry {
            ToolbarSidebarEntry::Action { action_id } => Self::Action { action_id },
            ToolbarSidebarEntry::Favourite { location_uri } => Self::Favourite { location_uri },
            ToolbarSidebarEntry::Separator => Self::Separator,
        }
    }
}

impl From<fm_transport_dto::ToolbarSidebarEntryDto> for ToolbarSidebarEntry {
    fn from(entry: fm_transport_dto::ToolbarSidebarEntryDto) -> Self {
        match entry {
            fm_transport_dto::ToolbarSidebarEntryDto::Action { action_id } => {
                Self::Action { action_id }
            }
            fm_transport_dto::ToolbarSidebarEntryDto::Favourite { location_uri } => {
                Self::Favourite { location_uri }
            }
            fm_transport_dto::ToolbarSidebarEntryDto::Separator => Self::Separator,
        }
    }
}

/// The versioned file that holds one user layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ToolbarLayoutDocument {
    pub schema_version: u32,
    pub items: Vec<ToolbarLayoutItem>,
    /// Sidebar entries, in display order.
    #[serde(default)]
    pub sidebar: Vec<ToolbarSidebarEntry>,
}

impl ToolbarLayoutDocument {
    fn check(&self) -> Result<(), ToolbarLayoutError> {
        if self.items.len() > MAX_ITEMS {
            return Err(ToolbarLayoutError::Invalid("too many toolbar items"));
        }
        let mut seen = HashSet::new();
        let mut overflow_markers = 0;
        for item in &self.items {
            match item {
                ToolbarLayoutItem::Overflow => overflow_markers += 1,
                ToolbarLayoutItem::Separator => {}
                ToolbarLayoutItem::Action { action_id, .. } => {
                    check_action_id(action_id)?;
                    if !seen.insert(action_id.as_str()) {
                        return Err(ToolbarLayoutError::Invalid("action placed twice"));
                    }
                }
            }
        }
        if overflow_markers > 1 {
            return Err(ToolbarLayoutError::Invalid("more than one overflow marker"));
        }
        if self.sidebar.len() > MAX_SIDEBAR_ENTRIES {
            return Err(ToolbarLayoutError::Invalid("too many sidebar entries"));
        }
        let mut sidebar_seen = HashSet::new();
        for entry in &self.sidebar {
            match entry {
                ToolbarSidebarEntry::Action { action_id } => check_action_id(action_id)?,
                ToolbarSidebarEntry::Favourite { location_uri } => {
                    check_location_uri(location_uri)?
                }
                ToolbarSidebarEntry::Separator => continue,
            }
            if !sidebar_seen.insert(entry.clone()) {
                return Err(ToolbarLayoutError::Invalid("sidebar entry listed twice"));
            }
        }
        Ok(())
    }
}

/// A favourite location's URI: non-empty and bounded. The URI is provider-neutral text.
fn check_location_uri(location_uri: &str) -> Result<(), ToolbarLayoutError> {
    if location_uri.is_empty() || location_uri.chars().count() > MAX_LOCATION_URI_CHARS {
        return Err(ToolbarLayoutError::Invalid("malformed favourite location"));
    }
    Ok(())
}

/// Action ids are registry ids: bounded, and limited to letters, digits, dots, underscores and dashes.
fn check_action_id(action_id: &str) -> Result<(), ToolbarLayoutError> {
    if action_id.is_empty()
        || action_id.chars().count() > MAX_ACTION_ID_CHARS
        || !action_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err(ToolbarLayoutError::Invalid("malformed action id"));
    }
    Ok(())
}

impl VersionedDocument for ToolbarLayoutDocument {
    type MigrationError = ToolbarLayoutError;

    const FILE_NAME: &'static str = "toolbar-layout.json";
    const CURRENT_SCHEMA_VERSION: u32 = DOCUMENT_SCHEMA_VERSION;

    fn migrate(value: Value, version: u32) -> Result<Value, Self::MigrationError> {
        match version {
            DOCUMENT_SCHEMA_VERSION => Ok(value),
            _ => Err(ToolbarLayoutError::Invalid("unsupported schema version")),
        }
    }

    fn validate(&self) -> Result<(), Self::MigrationError> {
        self.check()
    }
}

/// Thread-safe holder of the saved layout, rewritten as one file on every change.
pub(crate) struct ToolbarLayoutService {
    store: SettingsStore,
    document: Mutex<Option<ToolbarLayoutDocument>>,
    /// False when the stored file could not be read; nothing is written then, so an unreadable
    /// layout is never replaced by a save.
    writable: bool,
}

impl ToolbarLayoutService {
    /// Loads the saved layout. A missing file means the shipped default (`None`).
    pub(crate) fn new(settings: &SettingsStore) -> Result<Self, ToolbarLayoutError> {
        let directory = settings.directory().join(STORE_DIRECTORY);
        fs::create_dir_all(&directory).map_err(|_| ToolbarLayoutError::Persistence)?;
        let store = SettingsStore::new(directory);
        let document = store
            .load_document::<ToolbarLayoutDocument>()
            .map_err(|_| ToolbarLayoutError::Persistence)?;
        Ok(Self {
            store,
            document: Mutex::new(document),
            writable: true,
        })
    }

    /// A read-only service that reports the default and refuses to save.
    pub(crate) fn unavailable(settings: &SettingsStore) -> Self {
        Self {
            store: SettingsStore::new(settings.directory().join(STORE_DIRECTORY)),
            document: Mutex::new(None),
            writable: false,
        }
    }

    /// The saved layout, or `None` when the user has never changed the default.
    pub(crate) fn get(&self) -> Result<Option<ToolbarLayoutDocument>, ToolbarLayoutError> {
        Ok(self.lock()?.clone())
    }

    /// Replaces the saved layout after validating it.
    pub(crate) fn save(
        &self,
        items: Vec<ToolbarLayoutItem>,
        sidebar: Vec<ToolbarSidebarEntry>,
    ) -> Result<ToolbarLayoutDocument, ToolbarLayoutError> {
        self.require_writable()?;
        let document = ToolbarLayoutDocument {
            schema_version: DOCUMENT_SCHEMA_VERSION,
            items,
            sidebar,
        };
        document.check()?;
        let mut current = self.lock()?;
        self.store
            .save_document(&document)
            .map_err(|_| ToolbarLayoutError::Persistence)?;
        *current = Some(document.clone());
        Ok(document)
    }

    /// Forgets the saved layout so the shipped default applies again.
    pub(crate) fn reset(&self) -> Result<(), ToolbarLayoutError> {
        self.require_writable()?;
        let mut current = self.lock()?;
        match fs::remove_file(self.store.document_path::<ToolbarLayoutDocument>()) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(ToolbarLayoutError::Persistence),
        }
        *current = None;
        Ok(())
    }

    fn require_writable(&self) -> Result<(), ToolbarLayoutError> {
        if self.writable {
            Ok(())
        } else {
            Err(ToolbarLayoutError::Persistence)
        }
    }

    fn lock(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, Option<ToolbarLayoutDocument>>, ToolbarLayoutError> {
        self.document
            .lock()
            .map_err(|_| ToolbarLayoutError::Persistence)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn action(id: &str, labels: ToolbarLabelMode) -> ToolbarLayoutItem {
        ToolbarLayoutItem::Action {
            action_id: id.to_owned(),
            labels,
        }
    }

    fn save(
        service: &ToolbarLayoutService,
        items: Vec<ToolbarLayoutItem>,
    ) -> Result<ToolbarLayoutDocument, ToolbarLayoutError> {
        service.save(items, Vec::new())
    }

    fn service(root: &std::path::Path) -> ToolbarLayoutService {
        ToolbarLayoutService::new(&SettingsStore::new(root.to_path_buf())).unwrap()
    }

    #[test]
    fn wire_format_matches_the_frontend_model() {
        let item = action("core.parent", ToolbarLabelMode::IconText);
        let json = serde_json::to_value(&item).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"kind": "action", "actionId": "core.parent", "labels": "icon-text"})
        );
        assert_eq!(
            serde_json::to_value(ToolbarLayoutItem::Separator).unwrap(),
            serde_json::json!({"kind": "separator"})
        );
    }

    #[test]
    fn missing_file_means_no_saved_layout() {
        let root = tempdir().unwrap();
        assert_eq!(service(root.path()).get().unwrap(), None);
    }

    #[test]
    fn saved_layout_round_trips_through_a_new_service() {
        let root = tempdir().unwrap();
        let items = vec![
            action("core.copy", ToolbarLabelMode::Icon),
            ToolbarLayoutItem::Separator,
            action("core.palette", ToolbarLabelMode::IconText),
        ];
        save(&service(root.path()), items.clone()).unwrap();
        let reloaded = service(root.path()).get().unwrap().unwrap();
        assert_eq!(reloaded.items, items);
        assert_eq!(reloaded.schema_version, DOCUMENT_SCHEMA_VERSION);
    }

    #[test]
    fn rejects_duplicate_actions_and_malformed_ids() {
        let root = tempdir().unwrap();
        let svc = service(root.path());
        let duplicate = vec![
            action("core.copy", ToolbarLabelMode::Icon),
            action("core.copy", ToolbarLabelMode::IconText),
        ];
        assert_eq!(
            save(&svc, duplicate),
            Err(ToolbarLayoutError::Invalid("action placed twice"))
        );
        assert_eq!(
            save(&svc, vec![action("bad id", ToolbarLabelMode::Icon)]),
            Err(ToolbarLayoutError::Invalid("malformed action id"))
        );
        assert_eq!(
            save(&svc, vec![action("", ToolbarLabelMode::Icon)]),
            Err(ToolbarLayoutError::Invalid("malformed action id"))
        );
        assert_eq!(svc.get().unwrap(), None);
    }

    #[test]
    fn rejects_too_many_items() {
        let root = tempdir().unwrap();
        let items = (0..=MAX_ITEMS)
            .map(|index| action(&format!("core.a{index}"), ToolbarLabelMode::Icon))
            .collect();
        assert_eq!(
            save(&service(root.path()), items),
            Err(ToolbarLayoutError::Invalid("too many toolbar items"))
        );
    }

    #[test]
    fn reset_removes_the_saved_layout() {
        let root = tempdir().unwrap();
        let svc = service(root.path());
        save(&svc, vec![action("core.copy", ToolbarLabelMode::Icon)]).unwrap();
        svc.reset().unwrap();
        assert_eq!(svc.get().unwrap(), None);
        assert_eq!(service(root.path()).get().unwrap(), None);
    }

    #[test]
    fn newer_schema_version_is_not_overwritten() {
        let root = tempdir().unwrap();
        let directory = root.path().join(STORE_DIRECTORY);
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("toolbar-layout.json");
        fs::write(&path, r#"{"schemaVersion": 2, "items": []}"#).unwrap();
        assert!(ToolbarLayoutService::new(&SettingsStore::new(root.path().to_path_buf())).is_err());
        let read_only =
            ToolbarLayoutService::unavailable(&SettingsStore::new(root.path().to_path_buf()));
        assert_eq!(
            save(&read_only, vec![ToolbarLayoutItem::Separator]),
            Err(ToolbarLayoutError::Persistence)
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            r#"{"schemaVersion": 2, "items": []}"#
        );
    }

    #[test]
    fn overflow_marker_and_sidebar_round_trip() {
        let root = tempdir().unwrap();
        let items = vec![
            action("core.parent", ToolbarLabelMode::Icon),
            ToolbarLayoutItem::Overflow,
            action("core.copy", ToolbarLabelMode::Icon),
        ];
        // Separators may repeat: each one ends a group.
        let sidebar = vec![
            ToolbarSidebarEntry::Action {
                action_id: "core.copyPath".to_owned(),
            },
            ToolbarSidebarEntry::Separator,
            ToolbarSidebarEntry::Favourite {
                location_uri: "file:///home/a".to_owned(),
            },
            ToolbarSidebarEntry::Separator,
            ToolbarSidebarEntry::Action {
                action_id: "client.chat".to_owned(),
            },
        ];
        service(root.path())
            .save(items.clone(), sidebar.clone())
            .unwrap();
        let reloaded = service(root.path()).get().unwrap().unwrap();
        assert_eq!(reloaded.items, items);
        assert_eq!(reloaded.sidebar, sidebar);
        assert_eq!(
            serde_json::to_value(ToolbarLayoutItem::Overflow).unwrap(),
            serde_json::json!({"kind": "overflow"})
        );
    }

    #[test]
    fn rejects_a_second_overflow_marker_and_bad_sidebar_entries() {
        let root = tempdir().unwrap();
        let svc = service(root.path());
        assert_eq!(
            svc.save(
                vec![ToolbarLayoutItem::Overflow, ToolbarLayoutItem::Overflow],
                Vec::new()
            ),
            Err(ToolbarLayoutError::Invalid("more than one overflow marker"))
        );
        assert_eq!(
            svc.save(
                Vec::new(),
                vec![
                    ToolbarSidebarEntry::Action {
                        action_id: "core.copy".to_owned(),
                    },
                    ToolbarSidebarEntry::Action {
                        action_id: "core.copy".to_owned(),
                    },
                ],
            ),
            Err(ToolbarLayoutError::Invalid("sidebar entry listed twice"))
        );
        assert_eq!(
            svc.save(
                Vec::new(),
                vec![ToolbarSidebarEntry::Action {
                    action_id: "not valid".to_owned(),
                }],
            ),
            Err(ToolbarLayoutError::Invalid("malformed action id"))
        );
        assert_eq!(
            svc.save(
                Vec::new(),
                (0..=MAX_SIDEBAR_ENTRIES)
                    .map(|i| ToolbarSidebarEntry::Action {
                        action_id: format!("core.s{i}"),
                    })
                    .collect()
            ),
            Err(ToolbarLayoutError::Invalid("too many sidebar entries"))
        );
        assert_eq!(svc.get().unwrap(), None);
    }

    #[test]
    fn rejects_an_empty_favourite_location() {
        let root = tempdir().unwrap();
        assert_eq!(
            save(&service(root.path()), Vec::new()),
            Ok(ToolbarLayoutDocument {
                schema_version: DOCUMENT_SCHEMA_VERSION,
                items: Vec::new(),
                sidebar: Vec::new(),
            })
        );
        assert_eq!(
            service(root.path()).save(
                Vec::new(),
                vec![ToolbarSidebarEntry::Favourite {
                    location_uri: String::new(),
                }],
            ),
            Err(ToolbarLayoutError::Invalid("malformed favourite location"))
        );
    }
}
