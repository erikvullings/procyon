//! Procyon's own tags (task 0330): named, coloured labels the person creates, that any file or
//! folder can carry on every platform and provider, kept in a small versioned JSON file instead
//! of extended attributes. A tag view (a search in `Tag` mode) lists everything carrying a tag.
//!
//! The store is keyed by location. Moves, renames and deletions Procyon performs itself keep it
//! in step through [`FileTagStore::relocate`] and [`FileTagStore::forget`]; a change made outside
//! the app leaves the tag on the old location, which a tag view then shows as unavailable.
//! macOS Finder tags (task 0136) are a separate system and are never read or written here.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use fm_domain::Location;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

use crate::error::ApplicationError;

/// File name inside the settings directory.
pub(crate) const FILE_TAGS_FILE_NAME: &str = "file-tags.json";
const SCHEMA_VERSION: u32 = 2;
/// Tagged entries kept at most, so the file and its in-memory copy stay bounded.
const MAX_TAGGED_ENTRIES: usize = 100_000;
/// Tags that can exist at once.
const MAX_TAGS: usize = 200;
/// Longest tag name, in characters.
const MAX_NAME_CHARS: usize = 40;

/// The fixed palette a tag picks its colour from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum TagColor {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    Pink,
    Teal,
    Brown,
    Indigo,
    Gray,
}

/// What can go wrong keeping the store.
#[derive(Debug, Error)]
pub(crate) enum TagError {
    /// The tag file could not be written.
    #[error("could not save tags: {0}")]
    Io(#[from] std::io::Error),
    /// The store holds as many tagged entries as it accepts.
    #[error("too many tagged entries (limit {MAX_TAGGED_ENTRIES})")]
    TooMany,
    /// As many tags exist as the store accepts.
    #[error("too many tags (limit {MAX_TAGS})")]
    TooManyTags,
    /// No tag has this id.
    #[error("unknown tag")]
    UnknownTag,
    /// A tag needs a name.
    #[error("a tag needs a name")]
    BlankName,
    /// Another tag already has this name.
    #[error("a tag named \"{0}\" already exists")]
    DuplicateName(String),
}

/// One tag the person created.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Tag {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) color: TagColor,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Tagged {
    location: Location,
    tags: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct TagFile {
    version: u32,
    /// Tags in the order they were created.
    #[serde(default)]
    tags: Vec<Tag>,
    #[serde(default)]
    entries: BTreeMap<String, Tagged>,
}

impl Default for TagFile {
    fn default() -> Self {
        Self {
            version: SCHEMA_VERSION,
            tags: Vec::new(),
            entries: BTreeMap::new(),
        }
    }
}

/// A tag and how many entries carry it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TagSummary {
    pub(crate) tag: Tag,
    pub(crate) count: usize,
}

fn key(location: &Location) -> String {
    format!("{}\0{}", location.provider_id.as_str(), location.uri)
}

fn is_inside(candidate: &Location, folder: &Location) -> bool {
    candidate.provider_id == folder.provider_id
        && candidate
            .uri
            .strip_prefix(folder.uri.trim_end_matches('/'))
            .is_some_and(|rest| rest.starts_with('/'))
}

fn clean_name(name: &str) -> Result<String, TagError> {
    let name: String = name.trim().chars().take(MAX_NAME_CHARS).collect();
    if name.is_empty() {
        return Err(TagError::BlankName);
    }
    Ok(name)
}

fn name_taken(file: &TagFile, name: &str, except: Option<&str>) -> bool {
    file.tags.iter().any(|tag| {
        Some(tag.id.as_str()) != except && tag.name.to_lowercase() == name.to_lowercase()
    })
}

/// Tags on disk and in memory.
pub(crate) struct FileTagStore {
    directory: PathBuf,
    state: Mutex<TagFile>,
}

impl FileTagStore {
    /// Opens the store in `directory`. A file that cannot be read as the current format is kept
    /// aside (`file-tags.json.unreadable`) rather than overwritten, and the store starts empty.
    #[must_use]
    pub(crate) fn load(directory: &Path) -> Self {
        let path = directory.join(FILE_TAGS_FILE_NAME);
        let state = match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<TagFile>(&bytes) {
                Ok(file) if file.version == SCHEMA_VERSION => file,
                _ => {
                    tracing::warn!(path = %path.display(), "the tag file is unreadable; keeping it aside");
                    let _ = std::fs::rename(&path, path.with_extension("json.unreadable"));
                    TagFile::default()
                }
            },
            Err(_) => TagFile::default(),
        };
        Self {
            directory: directory.to_path_buf(),
            state: Mutex::new(state),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, TagFile> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn save(&self, file: &TagFile) -> Result<(), TagError> {
        let bytes = serde_json::to_vec_pretty(file).map_err(std::io::Error::other)?;
        fm_settings::atomic_write(&self.directory, FILE_TAGS_FILE_NAME, &bytes)?;
        Ok(())
    }

    /// Applies `change` to a copy and keeps it only when it differs and saves.
    fn edit<T>(
        &self,
        change: impl FnOnce(&mut TagFile) -> Result<T, TagError>,
    ) -> Result<T, TagError> {
        let mut file = self.lock();
        let mut next = file.clone();
        let result = change(&mut next)?;
        if next != *file {
            self.save(&next)?;
            *file = next;
        }
        Ok(result)
    }

    /// The tag ids of every tagged location among `locations`.
    #[must_use]
    pub(crate) fn tags_for(&self, locations: &[Location]) -> Vec<(Location, Vec<String>)> {
        let file = self.lock();
        locations
            .iter()
            .filter_map(|location| {
                let tagged = file.entries.get(&key(location))?;
                Some((location.clone(), tagged.tags.iter().cloned().collect()))
            })
            .collect()
    }

    /// Creates a tag.
    ///
    /// # Errors
    /// A blank or duplicate name, too many tags, or the file could not be written.
    pub(crate) fn create(&self, name: &str, color: TagColor) -> Result<Tag, TagError> {
        let name = clean_name(name)?;
        self.edit(|file| {
            if file.tags.len() >= MAX_TAGS {
                return Err(TagError::TooManyTags);
            }
            if name_taken(file, &name, None) {
                return Err(TagError::DuplicateName(name.clone()));
            }
            let tag = Tag {
                id: Uuid::new_v4().to_string(),
                name,
                color,
            };
            file.tags.push(tag.clone());
            Ok(tag)
        })
    }

    /// Renames a tag and/or gives it another colour.
    ///
    /// # Errors
    /// An unknown tag, a blank or duplicate name, or the file could not be written.
    pub(crate) fn update(
        &self,
        id: &str,
        name: Option<&str>,
        color: Option<TagColor>,
    ) -> Result<(), TagError> {
        let name = name.map(clean_name).transpose()?;
        self.edit(|file| {
            if let Some(name) = &name
                && name_taken(file, name, Some(id))
            {
                return Err(TagError::DuplicateName(name.clone()));
            }
            let tag = file
                .tags
                .iter_mut()
                .find(|tag| tag.id == id)
                .ok_or(TagError::UnknownTag)?;
            if let Some(name) = name {
                tag.name = name;
            }
            if let Some(color) = color {
                tag.color = color;
            }
            Ok(())
        })
    }

    /// Deletes a tag and takes it off every entry.
    ///
    /// # Errors
    /// An unknown tag, or the file could not be written.
    pub(crate) fn delete(&self, id: &str) -> Result<(), TagError> {
        self.edit(|file| {
            let before = file.tags.len();
            file.tags.retain(|tag| tag.id != id);
            if file.tags.len() == before {
                return Err(TagError::UnknownTag);
            }
            for tagged in file.entries.values_mut() {
                tagged.tags.remove(id);
            }
            file.entries.retain(|_, tagged| !tagged.tags.is_empty());
            Ok(())
        })
    }

    /// Adds or removes tag `id` on each of `locations`.
    ///
    /// # Errors
    /// An unknown tag, too many tagged entries (nothing is changed then), or the file could not
    /// be written.
    pub(crate) fn assign(
        &self,
        locations: &[Location],
        id: &str,
        assigned: bool,
    ) -> Result<(), TagError> {
        self.edit(|file| {
            if assigned && !file.tags.iter().any(|tag| tag.id == id) {
                return Err(TagError::UnknownTag);
            }
            for location in locations {
                let entry_key = key(location);
                if assigned {
                    file.entries
                        .entry(entry_key)
                        .or_insert_with(|| Tagged {
                            location: location.clone(),
                            tags: BTreeSet::new(),
                        })
                        .tags
                        .insert(id.to_owned());
                } else if let Some(tagged) = file.entries.get_mut(&entry_key) {
                    tagged.tags.remove(id);
                    if tagged.tags.is_empty() {
                        file.entries.remove(&entry_key);
                    }
                }
            }
            if file.entries.len() > MAX_TAGGED_ENTRIES {
                return Err(TagError::TooMany);
            }
            Ok(())
        })
    }

    /// Every tag, in creation order, with how many entries carry it.
    #[must_use]
    pub(crate) fn summary(&self) -> Vec<TagSummary> {
        let file = self.lock();
        file.tags
            .iter()
            .map(|tag| TagSummary {
                tag: tag.clone(),
                count: file
                    .entries
                    .values()
                    .filter(|tagged| tagged.tags.contains(&tag.id))
                    .count(),
            })
            .collect()
    }

    /// Locations carrying every one of the tags `ids`, ordered by URI. No ids match nothing.
    #[must_use]
    pub(crate) fn locations_with(&self, ids: &[String]) -> Vec<Location> {
        if ids.is_empty() {
            return Vec::new();
        }
        let file = self.lock();
        let mut found: Vec<Location> = file
            .entries
            .values()
            .filter(|tagged| ids.iter().all(|id| tagged.tags.contains(id)))
            .map(|tagged| tagged.location.clone())
            .collect();
        found.sort_by(|a, b| a.uri.cmp(&b.uri));
        found
    }

    /// Follows a move or rename: tags on `from` and on everything inside it move to `to`.
    ///
    /// # Errors
    /// The tag file could not be written.
    pub(crate) fn relocate(&self, from: &Location, to: &Location) -> Result<(), TagError> {
        self.edit(|file| {
            let moved: Vec<String> = file
                .entries
                .iter()
                .filter(|(_, tagged)| tagged.location == *from || is_inside(&tagged.location, from))
                .map(|(entry_key, _)| entry_key.clone())
                .collect();
            for old_key in moved {
                let Some(mut tagged) = file.entries.remove(&old_key) else {
                    continue;
                };
                let rest = tagged
                    .location
                    .uri
                    .strip_prefix(from.uri.trim_end_matches('/'))
                    .unwrap_or_default()
                    .to_owned();
                tagged.location = Location::new(
                    to.provider_id.clone(),
                    format!("{}{rest}", to.uri.trim_end_matches('/')),
                );
                // An entry already tagged at the destination keeps both sets of tags.
                let destination = file
                    .entries
                    .entry(key(&tagged.location))
                    .or_insert_with(|| Tagged {
                        location: tagged.location.clone(),
                        tags: BTreeSet::new(),
                    });
                destination.tags.extend(tagged.tags);
            }
            Ok(())
        })
    }

    /// Follows a deletion: tags on `location` and on everything inside it are dropped.
    ///
    /// # Errors
    /// The tag file could not be written.
    pub(crate) fn forget(&self, location: &Location) -> Result<(), TagError> {
        self.edit(|file| {
            file.entries.retain(|_, tagged| {
                tagged.location != *location && !is_inside(&tagged.location, location)
            });
            Ok(())
        })
    }
}

impl From<TagColor> for fm_transport_dto::TagColorDto {
    fn from(color: TagColor) -> Self {
        match color {
            TagColor::Red => Self::Red,
            TagColor::Orange => Self::Orange,
            TagColor::Yellow => Self::Yellow,
            TagColor::Green => Self::Green,
            TagColor::Blue => Self::Blue,
            TagColor::Purple => Self::Purple,
            TagColor::Pink => Self::Pink,
            TagColor::Teal => Self::Teal,
            TagColor::Brown => Self::Brown,
            TagColor::Indigo => Self::Indigo,
            TagColor::Gray => Self::Gray,
        }
    }
}

impl From<fm_transport_dto::TagColorDto> for TagColor {
    fn from(color: fm_transport_dto::TagColorDto) -> Self {
        use fm_transport_dto::TagColorDto as Dto;
        match color {
            Dto::Red => Self::Red,
            Dto::Orange => Self::Orange,
            Dto::Yellow => Self::Yellow,
            Dto::Green => Self::Green,
            Dto::Blue => Self::Blue,
            Dto::Purple => Self::Purple,
            Dto::Pink => Self::Pink,
            Dto::Teal => Self::Teal,
            Dto::Brown => Self::Brown,
            Dto::Indigo => Self::Indigo,
            Dto::Gray => Self::Gray,
        }
    }
}

fn check_count(count: usize) -> Result<(), ApplicationError> {
    if count > fm_transport_dto::file_tags::MAX_TAG_LOCATIONS {
        return Err(ApplicationError::InvalidRequest(format!(
            "at most {} entries per call",
            fm_transport_dto::file_tags::MAX_TAG_LOCATIONS
        )));
    }
    Ok(())
}

impl From<TagError> for ApplicationError {
    fn from(error: TagError) -> Self {
        match error {
            TagError::UnknownTag => Self::NotFound,
            other => Self::InvalidRequest(other.to_string()),
        }
    }
}

impl From<Tag> for fm_transport_dto::FileTagDto {
    fn from(tag: Tag) -> Self {
        Self {
            id: tag.id,
            name: tag.name,
            color: tag.color.into(),
        }
    }
}

impl FileTagStore {
    /// The tags carried by the entries among `request.locations`.
    ///
    /// # Errors
    /// More entries than one call accepts.
    pub(crate) fn get_tags(
        &self,
        request: fm_transport_dto::GetFileTagsRequestDto,
    ) -> Result<fm_transport_dto::GetFileTagsResponseDto, ApplicationError> {
        check_count(request.locations.len())?;
        let locations: Vec<Location> = request.locations.into_iter().map(Into::into).collect();
        Ok(fm_transport_dto::GetFileTagsResponseDto {
            tags: self
                .tags_for(&locations)
                .into_iter()
                .map(|(location, tag_ids)| fm_transport_dto::FileTagsDto {
                    location: location.into(),
                    tag_ids,
                })
                .collect(),
        })
    }

    /// Adds or removes one tag on the requested entries.
    ///
    /// # Errors
    /// Too many entries, an unknown tag, or the store could not be saved.
    pub(crate) fn assign_tag(
        &self,
        request: fm_transport_dto::AssignFileTagRequestDto,
    ) -> Result<(), ApplicationError> {
        check_count(request.locations.len())?;
        let locations: Vec<Location> = request.locations.into_iter().map(Into::into).collect();
        Ok(self.assign(&locations, &request.tag_id, request.assigned)?)
    }

    /// Every tag with its entry count.
    #[must_use]
    pub(crate) fn list_tags(&self) -> fm_transport_dto::ListFileTagsResponseDto {
        fm_transport_dto::ListFileTagsResponseDto {
            tags: self
                .summary()
                .into_iter()
                .map(|summary| fm_transport_dto::TagSummaryDto {
                    tag: summary.tag.into(),
                    count: u32::try_from(summary.count).unwrap_or(u32::MAX),
                })
                .collect(),
        }
    }

    /// Creates a tag.
    ///
    /// # Errors
    /// A blank or duplicate name, too many tags, or the store could not be saved.
    pub(crate) fn create_tag(
        &self,
        request: fm_transport_dto::CreateFileTagRequestDto,
    ) -> Result<fm_transport_dto::FileTagDto, ApplicationError> {
        Ok(self.create(&request.name, request.color.into())?.into())
    }

    /// Renames a tag and/or recolours it.
    ///
    /// # Errors
    /// An unknown tag, a blank or duplicate name, or the store could not be saved.
    pub(crate) fn update_tag(
        &self,
        request: fm_transport_dto::UpdateFileTagRequestDto,
    ) -> Result<(), ApplicationError> {
        Ok(self.update(
            &request.id,
            request.name.as_deref(),
            request.color.map(Into::into),
        )?)
    }

    /// Deletes a tag everywhere.
    ///
    /// # Errors
    /// An unknown tag, or the store could not be saved.
    pub(crate) fn delete_tag(&self, id: &str) -> Result<(), ApplicationError> {
        Ok(self.delete(id)?)
    }
}

/// Keeps the store in step with an operation Procyon completed: a move or rename carries tags to
/// the new location (the undo plan names where each entry ended up), a deletion drops them.
/// Operations that did not complete, and copies, change nothing.
pub(crate) fn follow_operation(store: &FileTagStore, operation: &fm_operations::Operation) {
    use fm_operations::{OperationKind, OperationState, UndoAction};
    if !matches!(
        operation.state,
        OperationState::Completed | OperationState::CompletedWithWarnings
    ) {
        return;
    }
    let result = match operation.kind {
        OperationKind::Move | OperationKind::Rename => {
            let actions = operation
                .undo
                .plan
                .iter()
                .flat_map(|plan| plan.actions.iter());
            let mut result = Ok(());
            for action in actions {
                let (original, current) = match action {
                    UndoAction::MoveBack {
                        original, current, ..
                    } => (original, &current.entry.location),
                    UndoAction::CrossProviderMoveBack {
                        original,
                        current_root,
                        ..
                    } => (original, &current_root.entry.location),
                    _ => continue,
                };
                result = result.and(store.relocate(original, current));
            }
            result
        }
        OperationKind::Delete | OperationKind::Trash | OperationKind::MoveToArchive => operation
            .sources
            .iter()
            .try_for_each(|source| store.forget(&source.location)),
        _ => Ok(()),
    };
    if let Err(error) = result {
        tracing::warn!(%error, "could not keep file tags in step with an operation");
    }
}

#[cfg(test)]
mod tests {
    use fm_domain::ProviderId;

    use super::*;

    fn at(uri: &str) -> Location {
        Location::new(ProviderId::new("local"), uri.to_owned())
    }

    fn store() -> (tempfile::TempDir, FileTagStore) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = FileTagStore::load(dir.path());
        (dir, store)
    }

    fn tag(store: &FileTagStore, name: &str, color: TagColor) -> String {
        store.create(name, color).expect("create").id
    }

    fn ids(store: &FileTagStore, location: &Location) -> Vec<String> {
        store
            .tags_for(std::slice::from_ref(location))
            .into_iter()
            .flat_map(|(_, tags)| tags)
            .collect()
    }

    #[test]
    fn a_tag_is_added_listed_and_removed_again() {
        let (_dir, store) = store();
        let file = at("file:///a/report.txt");
        let urgent = tag(&store, "Urgent", TagColor::Red);
        let done = tag(&store, "Done", TagColor::Green);
        store
            .assign(std::slice::from_ref(&file), &urgent, true)
            .expect("tag");
        store
            .assign(std::slice::from_ref(&file), &done, true)
            .expect("tag");
        assert_eq!(ids(&store, &file).len(), 2);
        store
            .assign(std::slice::from_ref(&file), &urgent, false)
            .expect("untag");
        assert_eq!(ids(&store, &file), vec![done.clone()]);
        store
            .assign(std::slice::from_ref(&file), &done, false)
            .expect("untag");
        assert!(ids(&store, &file).is_empty());
    }

    #[test]
    fn tags_and_assignments_survive_a_restart() {
        let (dir, store) = store();
        let file = at("file:///a/b.txt");
        let id = tag(&store, "  Done  ", TagColor::Green);
        store
            .assign(std::slice::from_ref(&file), &id, true)
            .expect("tag");
        let reopened = FileTagStore::load(dir.path());
        assert_eq!(
            reopened.locations_with(std::slice::from_ref(&id)),
            vec![file]
        );
        let summary = reopened.summary();
        assert_eq!(
            (
                summary[0].tag.name.as_str(),
                summary[0].tag.color,
                summary[0].count
            ),
            ("Done", TagColor::Green, 1)
        );
    }

    #[test]
    fn names_are_required_unique_ignoring_case_and_bounded() {
        let (_dir, store) = store();
        assert!(matches!(
            store.create("   ", TagColor::Red),
            Err(TagError::BlankName)
        ));
        let id = tag(&store, "Urgent", TagColor::Red);
        assert!(matches!(
            store.create("urgent", TagColor::Blue),
            Err(TagError::DuplicateName(_))
        ));
        // Keeping its own name while changing the colour is fine.
        store
            .update(&id, Some("URGENT"), Some(TagColor::Orange))
            .expect("rename");
        let long = store
            .create(&"x".repeat(100), TagColor::Gray)
            .expect("long");
        assert_eq!(long.name.chars().count(), MAX_NAME_CHARS);
    }

    #[test]
    fn a_tag_is_renamed_and_recoloured_in_place() {
        let (_dir, store) = store();
        let file = at("file:///a");
        let id = tag(&store, "Old", TagColor::Red);
        store
            .assign(std::slice::from_ref(&file), &id, true)
            .expect("tag");
        store
            .update(&id, Some("New"), Some(TagColor::Blue))
            .expect("update");
        let summary = store.summary();
        assert_eq!(
            (
                summary[0].tag.name.as_str(),
                summary[0].tag.color,
                summary[0].count
            ),
            ("New", TagColor::Blue, 1)
        );
        assert!(matches!(
            store.update("missing", Some("x"), None),
            Err(TagError::UnknownTag)
        ));
    }

    #[test]
    fn deleting_a_tag_takes_it_off_every_entry() {
        let (_dir, store) = store();
        let keep = tag(&store, "Keep", TagColor::Green);
        let drop = tag(&store, "Drop", TagColor::Red);
        let a = at("file:///a");
        let b = at("file:///b");
        store
            .assign(&[a.clone(), b.clone()], &drop, true)
            .expect("tag");
        store
            .assign(std::slice::from_ref(&a), &keep, true)
            .expect("tag");
        store.delete(&drop).expect("delete");
        assert_eq!(ids(&store, &a), vec![keep]);
        assert!(ids(&store, &b).is_empty());
        assert_eq!(store.summary().len(), 1);
        assert!(matches!(store.delete(&drop), Err(TagError::UnknownTag)));
    }

    #[test]
    fn an_unknown_tag_cannot_be_assigned() {
        let (_dir, store) = store();
        assert!(matches!(
            store.assign(&[at("file:///a")], "missing", true),
            Err(TagError::UnknownTag)
        ));
    }

    #[test]
    fn a_tag_view_needs_every_requested_tag() {
        let (_dir, store) = store();
        let red = tag(&store, "Red", TagColor::Red);
        let blue = tag(&store, "Blue", TagColor::Blue);
        let both = at("file:///both");
        let only = at("file:///red");
        store
            .assign(&[both.clone(), only.clone()], &red, true)
            .expect("tag");
        store
            .assign(std::slice::from_ref(&both), &blue, true)
            .expect("tag");
        assert_eq!(
            store.locations_with(std::slice::from_ref(&red)),
            vec![both.clone(), only]
        );
        assert_eq!(store.locations_with(&[red, blue]), vec![both]);
        assert!(store.locations_with(&[]).is_empty());
    }

    #[test]
    fn a_renamed_file_keeps_its_tag() {
        let (_dir, store) = store();
        let id = tag(&store, "T", TagColor::Red);
        store
            .assign(&[at("file:///a/old.txt")], &id, true)
            .expect("tag");
        store
            .relocate(&at("file:///a/old.txt"), &at("file:///a/new.txt"))
            .expect("relocate");
        assert_eq!(store.locations_with(&[id]), vec![at("file:///a/new.txt")]);
    }

    #[test]
    fn moving_a_folder_moves_the_tags_inside_it_and_nothing_else() {
        let (_dir, store) = store();
        let id = tag(&store, "T", TagColor::Blue);
        store
            .assign(
                &[
                    at("file:///a/dir"),
                    at("file:///a/dir/inner.txt"),
                    at("file:///a/dir2/other.txt"),
                    at("file:///a/dir.txt"),
                ],
                &id,
                true,
            )
            .expect("tag");
        store
            .relocate(&at("file:///a/dir"), &at("file:///b/dir"))
            .expect("relocate");
        assert_eq!(
            store.locations_with(&[id]),
            vec![
                at("file:///a/dir.txt"),
                at("file:///a/dir2/other.txt"),
                at("file:///b/dir"),
                at("file:///b/dir/inner.txt"),
            ]
        );
    }

    #[test]
    fn moving_onto_a_tagged_entry_merges_the_tags() {
        let (_dir, store) = store();
        let red = tag(&store, "Red", TagColor::Red);
        let blue = tag(&store, "Blue", TagColor::Blue);
        store.assign(&[at("file:///a/x")], &red, true).expect("tag");
        store
            .assign(&[at("file:///b/x")], &blue, true)
            .expect("tag");
        store
            .relocate(&at("file:///a/x"), &at("file:///b/x"))
            .expect("relocate");
        assert_eq!(ids(&store, &at("file:///b/x")).len(), 2);
    }

    #[test]
    fn deleting_a_folder_drops_the_tags_inside_it() {
        let (_dir, store) = store();
        let id = tag(&store, "T", TagColor::Gray);
        store
            .assign(
                &[
                    at("file:///a/dir"),
                    at("file:///a/dir/inner"),
                    at("file:///a/keep"),
                ],
                &id,
                true,
            )
            .expect("tag");
        store.forget(&at("file:///a/dir")).expect("forget");
        assert_eq!(store.locations_with(&[id]), vec![at("file:///a/keep")]);
    }

    #[test]
    fn providers_do_not_share_tags_for_the_same_uri_text() {
        let (_dir, store) = store();
        let id = tag(&store, "T", TagColor::Red);
        let remote = Location::new(ProviderId::new("sftp"), "file:///a/x".to_owned());
        store.assign(&[at("file:///a/x")], &id, true).expect("tag");
        assert!(ids(&store, &remote).is_empty());
    }

    #[test]
    fn an_unreadable_or_older_file_is_kept_aside_not_overwritten() {
        for content in [&b"{ not json"[..], br#"{"version": 1, "entries": {}}"#] {
            let dir = tempfile::tempdir().expect("tempdir");
            std::fs::write(dir.path().join(FILE_TAGS_FILE_NAME), content).expect("write");
            let store = FileTagStore::load(dir.path());
            assert!(dir.path().join("file-tags.json.unreadable").exists());
            store.create("T", TagColor::Red).expect("create");
            assert!(dir.path().join(FILE_TAGS_FILE_NAME).exists());
        }
    }
}
