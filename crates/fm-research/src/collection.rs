//! A folder of research files and what is remembered about its sources.

use std::collections::BTreeMap;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::ResearchError;
use crate::files::{append, read_state, record_files, refuse_link, scan, write_state};
use crate::known::KnownItems;
use crate::layout::{COMBINED_FILE, ConvertReport, Layout, convert, source_file_name};
use crate::record::ResearchRecord;

const COLLECTION_FILE: &str = "collection.json";
const CHANNELS_FILE: &str = "channels.json";
/// Held while a run writes. It stays behind empty: removing it could let two runs in.
const LOCK_FILE: &str = ".research.lock";
const COLLECTION_FORMAT: &str = "research-collection/1";

/// The kind of a source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    /// A YouTube channel or playlist.
    Youtube,
    /// A public Telegram channel.
    Telegram,
    /// A website, or a part of one.
    Web,
}

impl SourceKind {
    /// The name used in files.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Youtube => "youtube",
            Self::Telegram => "telegram",
            Self::Web => "web",
        }
    }
}

/// A source: its kind and its address, as the person gave it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SourceRef {
    /// What kind of source.
    pub kind: SourceKind,
    /// Its address or name.
    pub address: String,
}

/// A source of a collection and how far it was collected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceState {
    /// The source.
    #[serde(flatten)]
    pub source: SourceRef,
    /// The start of the period that is covered, Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub covered_from: Option<i64>,
    /// When the last run that read everything started, Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_complete: Option<i64>,
}

/// What a person chooses for a collection.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectionSettings {
    /// How records are divided over files.
    #[serde(default)]
    pub layout: Layout,
    /// The file of the combined layout, e.g. an export that is there already. Default
    /// `records.jsonl`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Languages wanted, most wanted first; empty for the original language.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub languages: Vec<String>,
    /// Whether comments are collected.
    #[serde(default)]
    pub comments: bool,
}

/// What is known about a channel, kept once instead of in every record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelDetails {
    /// The name people know it by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Its address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// How it describes itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Its country, when stated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    /// Subscribers when last collected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subscribers: Option<u64>,
}

/// `collection.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct StateFile {
    format: String,
    #[serde(flatten)]
    settings: CollectionSettings,
    #[serde(default)]
    sources: Vec<SourceState>,
}

/// What an append did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppendReport {
    /// Records written.
    pub new: usize,
    /// Records the collection already had.
    pub known: usize,
    /// Files that got records.
    pub files: Vec<PathBuf>,
    /// Files whose last record was unfinished, which was completed or removed.
    pub repaired: Vec<PathBuf>,
}

/// A collection, for reading.
#[derive(Debug, Clone)]
pub struct Collection {
    folder: PathBuf,
    state: StateFile,
    channels: BTreeMap<String, ChannelDetails>,
}

impl Collection {
    /// Whether `folder` has a collection.
    #[must_use]
    pub fn is_collection(folder: &Path) -> bool {
        folder.join(COLLECTION_FILE).is_file()
    }

    /// Reads the collection in `folder`.
    pub fn open(folder: &Path) -> Result<Self, ResearchError> {
        let path = folder.join(COLLECTION_FILE);
        let state: StateFile =
            read_state(&path)?.ok_or_else(|| ResearchError::NotACollection(folder.to_owned()))?;
        if state.format != COLLECTION_FORMAT {
            return Err(ResearchError::BadState {
                path,
                reason: format!("unknown format {:?}", state.format),
            });
        }
        check_settings(&state.settings)?;
        Ok(Self {
            folder: folder.to_owned(),
            state,
            channels: read_state(&folder.join(CHANNELS_FILE))?.unwrap_or_default(),
        })
    }

    /// The folder.
    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// What the person chose.
    #[must_use]
    pub fn settings(&self) -> &CollectionSettings {
        &self.state.settings
    }

    /// The sources, in the order they were added.
    #[must_use]
    pub fn sources(&self) -> &[SourceState] {
        &self.state.sources
    }

    /// What is known about a channel.
    #[must_use]
    pub fn channel(&self, kind: SourceKind, name: &str) -> Option<&ChannelDetails> {
        self.channels.get(&channel_key(kind, name))
    }

    /// The files with records.
    pub fn files(&self) -> Result<Vec<PathBuf>, ResearchError> {
        record_files(&self.folder)
    }
}

/// A collection being updated. No other run can update the folder while this exists.
#[derive(Debug)]
pub struct CollectionWriter {
    collection: Collection,
    known: KnownItems,
    _lock: File,
}

impl CollectionWriter {
    /// Makes `folder` a collection, creating the folder when needed. Research files that are there
    /// already, from a lost `collection.json` or another program, become part of it.
    pub fn create(folder: &Path, settings: CollectionSettings) -> Result<Self, ResearchError> {
        check_settings(&settings)?;
        std::fs::create_dir_all(folder).map_err(ResearchError::io(folder))?;
        let lock = lock(folder)?;
        if Collection::is_collection(folder) {
            return Err(ResearchError::AlreadyExists(folder.to_owned()));
        }
        let collection = Collection {
            folder: folder.to_owned(),
            state: StateFile {
                format: COLLECTION_FORMAT.to_owned(),
                settings,
                sources: Vec::new(),
            },
            channels: read_state(&folder.join(CHANNELS_FILE))?.unwrap_or_default(),
        };
        write_state(&folder.join(COLLECTION_FILE), &collection.state)?;
        Self::load(collection, lock)
    }

    /// Opens the collection in `folder` to update it.
    pub fn open(folder: &Path) -> Result<Self, ResearchError> {
        // Before locking, so a folder that is no collection stays untouched.
        Collection::open(folder)?;
        let lock = lock(folder)?;
        Self::load(Collection::open(folder)?, lock)
    }

    fn load(collection: Collection, lock: File) -> Result<Self, ResearchError> {
        let mut known = KnownItems::default();
        for path in collection.files()? {
            scan(&path, &mut known)?;
        }
        Ok(Self {
            collection,
            known,
            _lock: lock,
        })
    }

    /// The collection as it is now.
    #[must_use]
    pub fn collection(&self) -> &Collection {
        &self.collection
    }

    /// Whether this record's item is in the collection.
    #[must_use]
    pub fn contains(&self, record: &ResearchRecord) -> bool {
        self.known.contains(record)
    }

    /// Appends the records the collection does not have. Files without new records are not touched.
    /// Each file's records are written together; after an error the earlier files keep theirs.
    pub fn append(&mut self, records: &[ResearchRecord]) -> Result<AppendReport, ResearchError> {
        let mut names: Vec<String> = self
            .collection
            .files()?
            .iter()
            .filter_map(|path| Some(path.file_name()?.to_str()?.to_owned()))
            .collect();
        let mut batches: BTreeMap<String, (Vec<u8>, Vec<&ResearchRecord>)> = BTreeMap::new();
        let mut in_batch = KnownItems::default();
        let mut report = AppendReport::default();
        for record in records {
            if self.known.contains(record) || in_batch.contains(record) {
                report.known += 1;
                continue;
            }
            in_batch.add(record);
            let name = match self.collection.state.settings.layout {
                Layout::Combined => self.combined_file().to_owned(),
                Layout::PerSource => source_file_name(
                    record.kind,
                    record.channel.as_ref().map(|channel| channel.name.as_str()),
                    record
                        .channel
                        .as_ref()
                        .and_then(|channel| channel.title.as_deref()),
                    &names,
                ),
            };
            if !names.contains(&name) {
                names.push(name.clone());
            }
            let (bytes, added) = batches.entry(name).or_default();
            serde_json::to_writer(&mut *bytes, record)
                .map_err(|error| ResearchError::io(&self.collection.folder)(error.into()))?;
            bytes.push(b'\n');
            added.push(record);
        }
        for (name, (bytes, added)) in batches {
            let path = self.collection.folder.join(name);
            if append(&path, &bytes)? {
                report.repaired.push(path.clone());
            }
            for record in &added {
                self.known.add(record);
            }
            report.new += added.len();
            report.files.push(path);
        }
        Ok(report)
    }

    /// Adds a source or replaces how far it was collected.
    pub fn set_source(&mut self, state: SourceState) -> Result<(), ResearchError> {
        let sources = &mut self.collection.state.sources;
        match sources
            .iter_mut()
            .find(|known| known.source == state.source)
        {
            Some(known) if *known == state => return Ok(()),
            Some(known) => *known = state,
            None => sources.push(state),
        }
        self.save()
    }

    /// Stops collecting a source. Its records stay. `false` when it was no source.
    pub fn remove_source(&mut self, source: &SourceRef) -> Result<bool, ResearchError> {
        let sources = &mut self.collection.state.sources;
        let before = sources.len();
        sources.retain(|known| known.source != *source);
        if sources.len() == before {
            return Ok(false);
        }
        self.save()?;
        Ok(true)
    }

    /// Changes the languages and whether comments are collected.
    pub fn set_wanted(
        &mut self,
        languages: Vec<String>,
        comments: bool,
    ) -> Result<(), ResearchError> {
        self.collection.state.settings.languages = languages;
        self.collection.state.settings.comments = comments;
        self.save()
    }

    /// Remembers what is known about a channel.
    pub fn set_channel(
        &mut self,
        kind: SourceKind,
        name: &str,
        details: ChannelDetails,
    ) -> Result<(), ResearchError> {
        let key = channel_key(kind, name);
        if self.collection.channels.get(&key) == Some(&details) {
            return Ok(());
        }
        self.collection.channels.insert(key, details);
        write_state(
            &self.collection.folder.join(CHANNELS_FILE),
            &self.collection.channels,
        )
    }

    /// Divides the records over files in another way. No record is lost or doubled.
    pub fn convert_layout(&mut self, layout: Layout) -> Result<ConvertReport, ResearchError> {
        let report = convert(&self.collection.folder, layout, self.combined_file())?;
        self.collection.state.settings.layout = layout;
        self.save()?;
        Ok(report)
    }

    fn combined_file(&self) -> &str {
        self.collection
            .state
            .settings
            .file
            .as_deref()
            .unwrap_or(COMBINED_FILE)
    }

    fn save(&self) -> Result<(), ResearchError> {
        write_state(
            &self.collection.folder.join(COLLECTION_FILE),
            &self.collection.state,
        )
    }
}

fn channel_key(kind: SourceKind, name: &str) -> String {
    format!("{}:{name}", kind.as_str())
}

/// The file must be a plain name in the folder, also when `collection.json` was edited.
fn check_settings(settings: &CollectionSettings) -> Result<(), ResearchError> {
    let Some(file) = &settings.file else {
        return Ok(());
    };
    let extension = Path::new(file).extension();
    let plain = !file.contains(['/', '\\', ':'])
        && extension.is_some_and(|extension| extension.eq_ignore_ascii_case("jsonl"));
    if plain {
        Ok(())
    } else {
        Err(ResearchError::BadSetting(format!(
            "{file:?} must be the name of a .jsonl file in the collection's folder"
        )))
    }
}

fn lock(folder: &Path) -> Result<File, ResearchError> {
    let path = folder.join(LOCK_FILE);
    refuse_link(&path)?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(ResearchError::io(&path))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(ResearchError::Busy(folder.to_owned())),
        Err(TryLockError::Error(error)) => Err(ResearchError::io(&path)(error)),
    }
}
