//! The link index of the notes folder (task 0531): what each note links to. It is brought up to
//! date from the folder's listing whenever it is asked, reading only notes whose size or
//! modification time changed, so edits made by Procyon or any other editor show at once and
//! nothing has to run while nobody looks.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use fm_domain::EntryId;
use tokio_util::sync::CancellationToken;

use super::format::split_note;
use super::links::{Link, parse_links, resolve, snippet};
use super::store::{MAX_NOTE_BYTES, MAX_WALK_FILES, NoteFile, NotesStore};

/// Most backlinks returned.
const MAX_BACKLINKS: usize = 200;

/// What tells that a note changed. The identity catches a save that keeps size and time.
type Stamp = (u64, Option<DateTime<Utc>>, EntryId);

struct IndexedNote {
    stamp: Stamp,
    file: NoteFile,
    title: String,
    /// Each link with its line's text.
    links: Vec<(Link, String)>,
}

/// One link to a note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Backlink {
    pub(crate) file: NoteFile,
    pub(crate) title: String,
    pub(crate) line: usize,
    pub(crate) snippet: String,
}

/// The links of one notes folder.
#[derive(Default)]
pub(crate) struct LinkIndex {
    root: String,
    notes: BTreeMap<String, IndexedNote>,
    truncated: bool,
}

impl LinkIndex {
    /// Brings the index up to date with the folder.
    pub(crate) async fn refresh(&mut self, store: &NotesStore) {
        if self.root != store.root().uri {
            self.root.clone_from(&store.root().uri);
            self.notes.clear();
        }
        let files = store.walk(&CancellationToken::new()).await;
        self.truncated = files.len() >= MAX_WALK_FILES;
        let present: BTreeSet<&str> = files.iter().map(|file| file.path.as_str()).collect();
        self.notes.retain(|path, _| present.contains(path.as_str()));
        for file in files {
            let stamp = (file.size, file.modified, file.id);
            if file.modified.is_some()
                && self
                    .notes
                    .get(&file.path)
                    .is_some_and(|note| note.stamp == stamp)
            {
                continue;
            }
            // An unreadable note (binary, too large) has no links but can still be linked to.
            let text = store
                .read_text(&file.location, MAX_NOTE_BYTES, &file.path)
                .await
                .unwrap_or_default();
            let title = split_note(&text)
                .0
                .and_then(|meta| meta.title)
                .unwrap_or_else(|| {
                    let name = file.path.rsplit('/').next().unwrap_or(&file.path);
                    name.rsplit_once('.')
                        .map_or(name, |(stem, _)| stem)
                        .to_owned()
                });
            let links = parse_links(&text)
                .into_iter()
                .map(|link| {
                    let line = snippet(&text, link.line);
                    (link, line)
                })
                .collect();
            self.notes.insert(
                file.path.clone(),
                IndexedNote {
                    stamp,
                    file,
                    title,
                    links,
                },
            );
        }
    }

    /// Whether the folder holds more notes than were indexed.
    pub(crate) fn truncated(&self) -> bool {
        self.truncated
    }

    /// Links to the note `path` from other notes, ordered by note and line.
    pub(crate) fn backlinks(&self, path: &str) -> Vec<Backlink> {
        let paths: BTreeSet<String> = self.notes.keys().cloned().collect();
        let mut found: Vec<Backlink> = Vec::new();
        for (source, note) in &self.notes {
            if source == path {
                continue;
            }
            for (link, line) in &note.links {
                if resolve(link, source, &paths).as_deref() == Some(path)
                    && !found
                        .last()
                        .is_some_and(|b| b.file.path == *source && b.line == link.line)
                {
                    found.push(Backlink {
                        file: note.file.clone(),
                        title: note.title.clone(),
                        line: link.line,
                        snippet: line.clone(),
                    });
                    if found.len() >= MAX_BACKLINKS {
                        return found;
                    }
                }
            }
        }
        found
    }
}
