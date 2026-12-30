//! Case files of a workspace, kept on this device (task 0484).
//!
//! Cases are the person's own work, so a store that cannot be read is an error and is never
//! overwritten.

pub mod manifest;
pub mod render;

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use fm_transport_dto::{CaseDto, CaseItemDto, CaseLogEntryDto};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::KnowledgeError;

/// Most items of one case.
pub const MAX_ITEMS: usize = 5_000;
/// Longest case name, note or tag.
const MAX_NAME_CHARS: usize = 200;
const MAX_NOTE_CHARS: usize = 10_000;

/// A change to one existing case.
pub enum CaseEdit {
    /// New name.
    Rename(String),
    /// Pins a resolved item.
    Add(Box<CaseItemDto>),
    /// Unpins an item.
    Remove(Uuid),
    /// Sets note and tags.
    Annotate {
        /// The item.
        item_id: Uuid,
        /// The note.
        note: String,
        /// The tags.
        tags: Vec<String>,
    },
    /// Records an export without changing anything else.
    Exported(String),
}

#[derive(Default, Serialize, Deserialize)]
struct StoreDocument {
    workspaces: BTreeMap<Uuid, Vec<CaseDto>>,
}

/// Owns the case file.
#[derive(Clone)]
pub struct CaseStore {
    path: PathBuf,
    lock: Arc<Mutex<()>>,
}

fn invalid(message: &str) -> KnowledgeError {
    KnowledgeError::InvalidRequest(message.to_owned())
}

fn name_of(name: &str) -> Result<String, KnowledgeError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARS {
        return Err(invalid("a case needs a name of at most 200 characters"));
    }
    Ok(name.to_owned())
}

fn entry(at_ms: i64, action: &str, detail: impl Into<String>) -> CaseLogEntryDto {
    CaseLogEntryDto {
        at_ms,
        action: action.to_owned(),
        detail: detail.into(),
    }
}

fn load(path: &Path) -> Result<StoreDocument, KnowledgeError> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| KnowledgeError::Internal),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(StoreDocument::default()),
        Err(_) => Err(KnowledgeError::Internal),
    }
}

fn save(path: &Path, document: &StoreDocument) -> Result<(), KnowledgeError> {
    let bytes = serde_json::to_vec(document).map_err(|_| KnowledgeError::Internal)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|_| KnowledgeError::Internal)?;
    }
    let temporary = path.with_extension("json.tmp");
    std::fs::File::create(&temporary)
        .and_then(|mut file| {
            file.write_all(&bytes)?;
            file.sync_all()
        })
        .map_err(|_| KnowledgeError::Internal)?;
    std::fs::rename(&temporary, path).map_err(|_| KnowledgeError::Internal)
}

impl CaseStore {
    /// Keeps cases in the file at `path`.
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            lock: Arc::default(),
        }
    }

    /// The cases of a workspace.
    ///
    /// # Errors
    /// [`KnowledgeError::Internal`] when the store cannot be read.
    pub fn list(&self, workspace: Uuid) -> Result<Vec<CaseDto>, KnowledgeError> {
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(load(&self.path)?
            .workspaces
            .remove(&workspace)
            .unwrap_or_default())
    }

    /// One case.
    ///
    /// # Errors
    /// [`KnowledgeError::NotFound`] when the workspace has no such case.
    pub fn get(&self, workspace: Uuid, case_id: Uuid) -> Result<CaseDto, KnowledgeError> {
        self.list(workspace)?
            .into_iter()
            .find(|case| case.id == case_id)
            .ok_or(KnowledgeError::NotFound)
    }

    /// Creates an empty case.
    ///
    /// # Errors
    /// [`KnowledgeError`] for an empty name or an unwritable store.
    pub fn create(
        &self,
        workspace: Uuid,
        name: &str,
        at_ms: i64,
    ) -> Result<CaseDto, KnowledgeError> {
        let name = name_of(name)?;
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        let mut document = load(&self.path)?;
        let case = CaseDto {
            id: Uuid::new_v4(),
            log: vec![entry(at_ms, "created", name.clone())],
            name,
            created_at_ms: at_ms,
            items: Vec::new(),
        };
        document
            .workspaces
            .entry(workspace)
            .or_default()
            .push(case.clone());
        save(&self.path, &document)?;
        Ok(case)
    }

    /// Applies one edit and logs it.
    ///
    /// # Errors
    /// [`KnowledgeError`] for an unknown case or item, an oversized value or an unwritable store.
    pub fn edit(
        &self,
        workspace: Uuid,
        case_id: Uuid,
        edit: CaseEdit,
        at_ms: i64,
    ) -> Result<CaseDto, KnowledgeError> {
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        let mut document = load(&self.path)?;
        let case = document
            .workspaces
            .get_mut(&workspace)
            .and_then(|cases| cases.iter_mut().find(|case| case.id == case_id))
            .ok_or(KnowledgeError::NotFound)?;
        let logged = match edit {
            CaseEdit::Rename(name) => {
                case.name = name_of(&name)?;
                entry(at_ms, "renamed", case.name.clone())
            }
            CaseEdit::Add(item) => {
                // Pinning the same passage under the same concept twice changes nothing.
                if case.items.iter().any(|held| {
                    held.source_id == item.source_id
                        && held.chunk_id == item.chunk_id
                        && held.concept_uri == item.concept_uri
                }) {
                    return Ok(case.clone());
                }
                if case.items.len() >= MAX_ITEMS {
                    return Err(invalid("the case is full"));
                }
                let logged = entry(at_ms, "added", describe(&item));
                case.items.push(*item);
                logged
            }
            CaseEdit::Remove(item_id) => {
                let index = case
                    .items
                    .iter()
                    .position(|item| item.id == item_id)
                    .ok_or(KnowledgeError::NotFound)?;
                entry(at_ms, "removed", describe(&case.items.remove(index)))
            }
            CaseEdit::Annotate {
                item_id,
                note,
                tags,
            } => {
                if note.chars().count() > MAX_NOTE_CHARS
                    || tags.len() > 50
                    || tags.iter().any(|tag| tag.chars().count() > MAX_NAME_CHARS)
                {
                    return Err(invalid("the note or its tags are too long"));
                }
                let item = case
                    .items
                    .iter_mut()
                    .find(|item| item.id == item_id)
                    .ok_or(KnowledgeError::NotFound)?;
                item.note = note;
                item.tags = tags;
                entry(at_ms, "annotated", describe(item))
            }
            CaseEdit::Exported(detail) => entry(at_ms, "exported", detail),
        };
        case.log.push(logged);
        let case = case.clone();
        save(&self.path, &document)?;
        Ok(case)
    }
}

fn describe(item: &CaseItemDto) -> String {
    let line = item
        .line
        .map_or_else(String::new, |line| format!(":{line}"));
    format!("{}{line}", item.title)
}

/// The line and byte offset a passage's provenance names, however deeply it is wrapped.
#[must_use]
pub fn position_of(provenance: &str) -> (Option<u64>, Option<u64>) {
    fn find(value: &serde_json::Value, depth: u8) -> Option<(Option<u64>, Option<u64>)> {
        if depth > 6 {
            return None;
        }
        match value {
            serde_json::Value::String(text) => serde_json::from_str(text)
                .ok()
                .and_then(|inner| find(&inner, depth + 1)),
            serde_json::Value::Object(map) => {
                let number = |names: &[&str]| {
                    names
                        .iter()
                        .find_map(|name| map.get(*name).and_then(serde_json::Value::as_u64))
                };
                let line = number(&["line", "start_line", "startLine"]);
                if line.is_some() {
                    return Some((line, number(&["byte_offset", "byteOffset"])));
                }
                map.values().find_map(|child| find(child, depth + 1))
            }
            serde_json::Value::Array(items) => {
                items.iter().find_map(|child| find(child, depth + 1))
            }
            _ => None,
        }
    }
    serde_json::from_str(provenance)
        .ok()
        .and_then(|value| find(&value, 0))
        .unwrap_or_default()
}

/// A display field retained with a JSON Lines record, by any of `names`.
#[must_use]
pub fn retained_field(provenance: &str, names: &[&str]) -> Option<String> {
    fn find(value: &serde_json::Value, names: &[&str], depth: u8) -> Option<String> {
        if depth > 6 {
            return None;
        }
        match value {
            serde_json::Value::String(text) => serde_json::from_str(text)
                .ok()
                .and_then(|inner| find(&inner, names, depth + 1)),
            serde_json::Value::Object(map) => {
                if let Some(fields) = map.get("retained").and_then(serde_json::Value::as_array) {
                    return names.iter().find_map(|name| {
                        fields.iter().find_map(|field| {
                            (field.get("key")?.as_str()? == *name)
                                .then(|| field.get("value")?.as_str().map(str::to_owned))?
                        })
                    });
                }
                map.values().find_map(|child| find(child, names, depth + 1))
            }
            serde_json::Value::Array(items) => {
                items.iter().find_map(|child| find(child, names, depth + 1))
            }
            _ => None,
        }
    }
    serde_json::from_str(provenance)
        .ok()
        .and_then(|value| find(&value, names, 0))
}

#[cfg(test)]
mod tests;
