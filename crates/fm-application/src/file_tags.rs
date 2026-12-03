//! Procyon's own colour tags (task 0330): a fixed palette of colour labels that any file or
//! folder can carry, on every platform and provider, kept in a small versioned JSON file instead
//! of extended attributes. A tag view (a search in `Tag` mode) lists everything carrying a colour.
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

use crate::error::ApplicationError;

/// File name inside the settings directory.
pub(crate) const FILE_TAGS_FILE_NAME: &str = "file-tags.json";
const SCHEMA_VERSION: u32 = 1;
/// Tagged entries kept at most, so the file and its in-memory copy stay bounded.
const MAX_TAGGED_ENTRIES: usize = 100_000;
/// Longest custom colour name, in characters.
const MAX_NAME_CHARS: usize = 40;

/// The fixed palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum TagColor {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    Gray,
}

impl TagColor {
    /// Every colour, in palette order.
    pub(crate) const ALL: [Self; 7] = [
        Self::Red,
        Self::Orange,
        Self::Yellow,
        Self::Green,
        Self::Blue,
        Self::Purple,
        Self::Gray,
    ];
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Tagged {
    location: Location,
    colors: BTreeSet<TagColor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct TagFile {
    version: u32,
    /// Custom names for colours; a colour without one shows its localised default.
    #[serde(default)]
    names: BTreeMap<TagColor, String>,
    #[serde(default)]
    entries: BTreeMap<String, Tagged>,
}

impl Default for TagFile {
    fn default() -> Self {
        Self {
            version: SCHEMA_VERSION,
            names: BTreeMap::new(),
            entries: BTreeMap::new(),
        }
    }
}

/// How many entries carry a colour, and its custom name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TagSummary {
    pub(crate) color: TagColor,
    pub(crate) name: Option<String>,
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

/// Colour tags on disk and in memory.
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

    /// The colours of every tagged location among `locations`.
    #[must_use]
    pub(crate) fn colors_for(&self, locations: &[Location]) -> Vec<(Location, Vec<TagColor>)> {
        let file = self.lock();
        locations
            .iter()
            .filter_map(|location| {
                let tagged = file.entries.get(&key(location))?;
                Some((location.clone(), tagged.colors.iter().copied().collect()))
            })
            .collect()
    }

    /// Adds or removes `color` on each of `locations`.
    ///
    /// # Errors
    /// [`TagError::TooMany`] when adding would exceed the limit; nothing is changed then.
    pub(crate) fn assign(
        &self,
        locations: &[Location],
        color: TagColor,
        assigned: bool,
    ) -> Result<(), TagError> {
        let mut file = self.lock();
        let mut next = file.clone();
        for location in locations {
            let entry_key = key(location);
            if assigned {
                next.entries
                    .entry(entry_key)
                    .or_insert_with(|| Tagged {
                        location: location.clone(),
                        colors: BTreeSet::new(),
                    })
                    .colors
                    .insert(color);
            } else if let Some(tagged) = next.entries.get_mut(&entry_key) {
                tagged.colors.remove(&color);
                if tagged.colors.is_empty() {
                    next.entries.remove(&entry_key);
                }
            }
        }
        if next.entries.len() > MAX_TAGGED_ENTRIES {
            return Err(TagError::TooMany);
        }
        if next == *file {
            return Ok(());
        }
        self.save(&next)?;
        *file = next;
        Ok(())
    }

    /// Every colour with its custom name and how many entries carry it.
    #[must_use]
    pub(crate) fn summary(&self) -> Vec<TagSummary> {
        let file = self.lock();
        TagColor::ALL
            .into_iter()
            .map(|color| TagSummary {
                color,
                name: file.names.get(&color).cloned(),
                count: file
                    .entries
                    .values()
                    .filter(|tagged| tagged.colors.contains(&color))
                    .count(),
            })
            .collect()
    }

    /// Locations carrying every one of `colors`, ordered by URI. No colours match nothing.
    #[must_use]
    pub(crate) fn locations_with(&self, colors: &[TagColor]) -> Vec<Location> {
        if colors.is_empty() {
            return Vec::new();
        }
        let file = self.lock();
        let mut found: Vec<Location> = file
            .entries
            .values()
            .filter(|tagged| colors.iter().all(|color| tagged.colors.contains(color)))
            .map(|tagged| tagged.location.clone())
            .collect();
        found.sort_by(|a, b| a.uri.cmp(&b.uri));
        found
    }

    /// Gives a colour a custom name; blank clears it.
    ///
    /// # Errors
    /// The tag file could not be written.
    pub(crate) fn set_name(&self, color: TagColor, name: Option<&str>) -> Result<(), TagError> {
        let name = name
            .map(|name| name.trim().chars().take(MAX_NAME_CHARS).collect::<String>())
            .filter(|name| !name.is_empty());
        let mut file = self.lock();
        let mut next = file.clone();
        match name {
            Some(name) => {
                next.names.insert(color, name);
            }
            None => {
                next.names.remove(&color);
            }
        }
        if next == *file {
            return Ok(());
        }
        self.save(&next)?;
        *file = next;
        Ok(())
    }

    /// Follows a move or rename: tags on `from` and on everything inside it move to `to`.
    ///
    /// # Errors
    /// The tag file could not be written.
    pub(crate) fn relocate(&self, from: &Location, to: &Location) -> Result<(), TagError> {
        let mut file = self.lock();
        let mut next = file.clone();
        let moved: Vec<String> = next
            .entries
            .iter()
            .filter(|(_, tagged)| tagged.location == *from || is_inside(&tagged.location, from))
            .map(|(entry_key, _)| entry_key.clone())
            .collect();
        if moved.is_empty() {
            return Ok(());
        }
        for old_key in moved {
            let Some(mut tagged) = next.entries.remove(&old_key) else {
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
            // An entry already tagged at the destination keeps both sets of colours.
            let destination = next
                .entries
                .entry(key(&tagged.location))
                .or_insert_with(|| Tagged {
                    location: tagged.location.clone(),
                    colors: BTreeSet::new(),
                });
            destination.colors.extend(tagged.colors);
        }
        self.save(&next)?;
        *file = next;
        Ok(())
    }

    /// Follows a deletion: tags on `location` and on everything inside it are dropped.
    ///
    /// # Errors
    /// The tag file could not be written.
    pub(crate) fn forget(&self, location: &Location) -> Result<(), TagError> {
        let mut file = self.lock();
        let before = file.entries.len();
        let mut next = file.clone();
        next.entries.retain(|_, tagged| {
            tagged.location != *location && !is_inside(&tagged.location, location)
        });
        if next.entries.len() == before {
            return Ok(());
        }
        self.save(&next)?;
        *file = next;
        Ok(())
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
        Self::InvalidRequest(error.to_string())
    }
}

impl FileTagStore {
    /// The tagged entries among `request.locations`.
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
                .colors_for(&locations)
                .into_iter()
                .map(|(location, colors)| fm_transport_dto::FileTagsDto {
                    location: location.into(),
                    colors: colors.into_iter().map(Into::into).collect(),
                })
                .collect(),
        })
    }

    /// Adds or removes one colour on the requested entries.
    ///
    /// # Errors
    /// Too many entries, or the store could not be saved.
    pub(crate) fn assign_tag(
        &self,
        request: fm_transport_dto::AssignFileTagRequestDto,
    ) -> Result<(), ApplicationError> {
        check_count(request.locations.len())?;
        let locations: Vec<Location> = request.locations.into_iter().map(Into::into).collect();
        Ok(self.assign(&locations, request.color.into(), request.assigned)?)
    }

    /// Every palette colour with its name and count.
    #[must_use]
    pub(crate) fn list_tags(&self) -> fm_transport_dto::ListFileTagsResponseDto {
        fm_transport_dto::ListFileTagsResponseDto {
            tags: self
                .summary()
                .into_iter()
                .map(|tag| fm_transport_dto::TagSummaryDto {
                    color: tag.color.into(),
                    name: tag.name,
                    count: u32::try_from(tag.count).unwrap_or(u32::MAX),
                })
                .collect(),
        }
    }

    /// Names (or, when blank, un-names) a colour.
    ///
    /// # Errors
    /// The store could not be saved.
    pub(crate) fn rename_tag(
        &self,
        request: fm_transport_dto::RenameFileTagRequestDto,
    ) -> Result<(), ApplicationError> {
        Ok(self.set_name(request.color.into(), request.name.as_deref())?)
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

    #[test]
    fn a_tag_is_added_listed_and_removed_again() {
        let (_dir, store) = store();
        let file = at("file:///a/report.txt");
        store
            .assign(std::slice::from_ref(&file), TagColor::Red, true)
            .expect("tag");
        store
            .assign(std::slice::from_ref(&file), TagColor::Blue, true)
            .expect("tag");
        assert_eq!(
            store.colors_for(std::slice::from_ref(&file)),
            vec![(file.clone(), vec![TagColor::Red, TagColor::Blue])]
        );
        store
            .assign(std::slice::from_ref(&file), TagColor::Red, false)
            .expect("untag");
        assert_eq!(
            store.colors_for(std::slice::from_ref(&file))[0].1,
            vec![TagColor::Blue]
        );
        store
            .assign(std::slice::from_ref(&file), TagColor::Blue, false)
            .expect("untag");
        assert!(store.colors_for(&[file]).is_empty());
    }

    #[test]
    fn tags_survive_a_restart() {
        let (dir, store) = store();
        let file = at("file:///a/b.txt");
        store
            .assign(std::slice::from_ref(&file), TagColor::Green, true)
            .expect("tag");
        store
            .set_name(TagColor::Green, Some("  Done  "))
            .expect("name");
        let reopened = FileTagStore::load(dir.path());
        assert_eq!(reopened.locations_with(&[TagColor::Green]), vec![file]);
        let green = reopened
            .summary()
            .into_iter()
            .find(|summary| summary.color == TagColor::Green)
            .expect("green");
        assert_eq!((green.count, green.name.as_deref()), (1, Some("Done")));
    }

    #[test]
    fn a_tag_view_needs_every_requested_colour() {
        let (_dir, store) = store();
        let both = at("file:///both");
        let red = at("file:///red");
        store
            .assign(&[both.clone(), red.clone()], TagColor::Red, true)
            .expect("tag");
        store
            .assign(std::slice::from_ref(&both), TagColor::Blue, true)
            .expect("tag");
        assert_eq!(
            store.locations_with(&[TagColor::Red]),
            vec![both.clone(), red]
        );
        assert_eq!(
            store.locations_with(&[TagColor::Red, TagColor::Blue]),
            vec![both]
        );
        assert!(store.locations_with(&[]).is_empty());
    }

    #[test]
    fn the_summary_lists_every_colour_with_its_count() {
        let (_dir, store) = store();
        store
            .assign(&[at("file:///a"), at("file:///b")], TagColor::Orange, true)
            .expect("tag");
        let summary = store.summary();
        assert_eq!(summary.len(), 7);
        assert_eq!(
            summary
                .iter()
                .map(|entry| (entry.color, entry.count))
                .filter(|(_, count)| *count > 0)
                .collect::<Vec<_>>(),
            vec![(TagColor::Orange, 2)]
        );
    }

    #[test]
    fn a_blank_name_clears_the_custom_name_and_long_names_are_cut() {
        let (_dir, store) = store();
        store.set_name(TagColor::Red, Some("Urgent")).expect("name");
        store.set_name(TagColor::Red, Some("   ")).expect("clear");
        assert_eq!(store.summary()[0].name, None);
        store
            .set_name(TagColor::Red, Some(&"x".repeat(100)))
            .expect("name");
        assert_eq!(
            store.summary()[0].name.as_deref().map(str::len),
            Some(MAX_NAME_CHARS)
        );
    }

    #[test]
    fn a_renamed_file_keeps_its_tag() {
        let (_dir, store) = store();
        store
            .assign(&[at("file:///a/old.txt")], TagColor::Red, true)
            .expect("tag");
        store
            .relocate(&at("file:///a/old.txt"), &at("file:///a/new.txt"))
            .expect("relocate");
        assert_eq!(
            store.locations_with(&[TagColor::Red]),
            vec![at("file:///a/new.txt")]
        );
    }

    #[test]
    fn moving_a_folder_moves_the_tags_inside_it_and_nothing_else() {
        let (_dir, store) = store();
        store
            .assign(
                &[
                    at("file:///a/dir"),
                    at("file:///a/dir/inner.txt"),
                    at("file:///a/dir2/other.txt"),
                    at("file:///a/dir.txt"),
                ],
                TagColor::Blue,
                true,
            )
            .expect("tag");
        store
            .relocate(&at("file:///a/dir"), &at("file:///b/dir"))
            .expect("relocate");
        assert_eq!(
            store.locations_with(&[TagColor::Blue]),
            vec![
                at("file:///a/dir.txt"),
                at("file:///a/dir2/other.txt"),
                at("file:///b/dir"),
                at("file:///b/dir/inner.txt"),
            ]
        );
    }

    #[test]
    fn moving_onto_a_tagged_entry_merges_the_colours() {
        let (_dir, store) = store();
        store
            .assign(&[at("file:///a/x")], TagColor::Red, true)
            .expect("tag");
        store
            .assign(&[at("file:///b/x")], TagColor::Blue, true)
            .expect("tag");
        store
            .relocate(&at("file:///a/x"), &at("file:///b/x"))
            .expect("relocate");
        assert_eq!(
            store.colors_for(&[at("file:///b/x")])[0].1,
            vec![TagColor::Red, TagColor::Blue]
        );
    }

    #[test]
    fn deleting_a_folder_drops_the_tags_inside_it() {
        let (_dir, store) = store();
        store
            .assign(
                &[
                    at("file:///a/dir"),
                    at("file:///a/dir/inner"),
                    at("file:///a/keep"),
                ],
                TagColor::Gray,
                true,
            )
            .expect("tag");
        store.forget(&at("file:///a/dir")).expect("forget");
        assert_eq!(
            store.locations_with(&[TagColor::Gray]),
            vec![at("file:///a/keep")]
        );
    }

    #[test]
    fn providers_do_not_share_tags_for_the_same_uri_text() {
        let (_dir, store) = store();
        let remote = Location::new(ProviderId::new("sftp"), "file:///a/x".to_owned());
        store
            .assign(&[at("file:///a/x")], TagColor::Red, true)
            .expect("tag");
        assert!(store.colors_for(&[remote]).is_empty());
    }

    #[test]
    fn an_unreadable_file_is_kept_aside_not_overwritten() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join(FILE_TAGS_FILE_NAME), b"{ not json").expect("write");
        let store = FileTagStore::load(dir.path());
        assert!(store.locations_with(&[TagColor::Red]).is_empty());
        assert!(dir.path().join("file-tags.json.unreadable").exists());
        store
            .assign(&[at("file:///a")], TagColor::Red, true)
            .expect("tag");
        assert!(dir.path().join(FILE_TAGS_FILE_NAME).exists());
    }

    #[test]
    fn a_newer_file_version_is_kept_aside() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            dir.path().join(FILE_TAGS_FILE_NAME),
            br#"{"version": 99, "entries": {}}"#,
        )
        .expect("write");
        let _store = FileTagStore::load(dir.path());
        assert!(dir.path().join("file-tags.json.unreadable").exists());
    }
}
