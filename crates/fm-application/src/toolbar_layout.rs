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
const MAX_ACTION_ID_CHARS: usize = 128;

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
        }
    }
}

/// The versioned file that holds one user layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ToolbarLayoutDocument {
    pub schema_version: u32,
    pub items: Vec<ToolbarLayoutItem>,
}

impl ToolbarLayoutDocument {
    fn check(&self) -> Result<(), ToolbarLayoutError> {
        if self.items.len() > MAX_ITEMS {
            return Err(ToolbarLayoutError::Invalid("too many toolbar items"));
        }
        let mut seen = HashSet::new();
        for item in &self.items {
            let ToolbarLayoutItem::Action { action_id, .. } = item else {
                continue;
            };
            if action_id.is_empty()
                || action_id.chars().count() > MAX_ACTION_ID_CHARS
                || !action_id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            {
                return Err(ToolbarLayoutError::Invalid("malformed action id"));
            }
            if !seen.insert(action_id.as_str()) {
                return Err(ToolbarLayoutError::Invalid("action placed twice"));
            }
        }
        Ok(())
    }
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
    ) -> Result<ToolbarLayoutDocument, ToolbarLayoutError> {
        self.require_writable()?;
        let document = ToolbarLayoutDocument {
            schema_version: DOCUMENT_SCHEMA_VERSION,
            items,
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
        service(root.path()).save(items.clone()).unwrap();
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
            svc.save(duplicate),
            Err(ToolbarLayoutError::Invalid("action placed twice"))
        );
        assert_eq!(
            svc.save(vec![action("bad id", ToolbarLabelMode::Icon)]),
            Err(ToolbarLayoutError::Invalid("malformed action id"))
        );
        assert_eq!(
            svc.save(vec![action("", ToolbarLabelMode::Icon)]),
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
            service(root.path()).save(items),
            Err(ToolbarLayoutError::Invalid("too many toolbar items"))
        );
    }

    #[test]
    fn reset_removes_the_saved_layout() {
        let root = tempdir().unwrap();
        let svc = service(root.path());
        svc.save(vec![action("core.copy", ToolbarLabelMode::Icon)])
            .unwrap();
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
            read_only.save(vec![ToolbarLayoutItem::Separator]),
            Err(ToolbarLayoutError::Persistence)
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            r#"{"schemaVersion": 2, "items": []}"#
        );
    }
}
