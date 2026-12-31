//! Keeps the chosen folders indexed: one thread each, which watches before it walks and applies
//! the changes afterwards, so no change falls between the two. An index is only searched while
//! its changes are being followed.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, TryLockError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use fm_search_acceleration::{
    LocalPathReference, SearchAcceleration, SearchAccelerationCapabilities,
    SearchAccelerationError, SearchAccelerationPredicate, SearchAccelerationRequest,
    SearchAccelerationResult, SearchAccelerationScope,
};
use notify::event::{EventKind, Flag, ModifyKind};
use notify::{RecursiveMode, Watcher as _};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::table::{NameIndex, NameIndexError};

const SETTINGS_FILE: &str = "settings.json";
/// Changes are gathered this long before they are applied.
const SETTLE: Duration = Duration::from_millis(300);
/// How long a changed index may stay unsaved.
const SAVE_EVERY: Duration = Duration::from_secs(300);

/// What the person chose.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NameIndexSettings {
    /// Folders to index; none means the index is off.
    pub folders: Vec<PathBuf>,
    /// Folder names left out besides the built-in ones.
    #[serde(default)]
    pub excluded: Vec<String>,
}

/// How far one folder's index is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderState {
    /// Being walked; searches do not use it yet.
    Building,
    /// Current and in use.
    Ready,
    /// Not in use, and why.
    Failed(String),
}

/// One indexed folder, for display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderStatus {
    /// The folder.
    pub root: PathBuf,
    /// How far it is.
    pub state: FolderState,
    /// Names held.
    pub entries: usize,
    /// Size of the saved index.
    pub bytes: u64,
}

struct Shared {
    root: PathBuf,
    file: PathBuf,
    index: RwLock<Option<NameIndex>>,
    state: Mutex<FolderState>,
    /// Names held, kept apart so that asking never waits for the index.
    count: AtomicUsize,
    cancellation: CancellationToken,
    /// The folder is no longer wanted, so the thread saves nothing.
    discard: AtomicBool,
}

impl Shared {
    fn set(&self, state: FolderState) {
        *lock(&self.state) = state;
    }

    fn publish(&self, index: Option<NameIndex>) {
        self.count
            .store(index.as_ref().map_or(0, NameIndex::len), Ordering::Relaxed);
        *self.index.write().unwrap_or_else(PoisonError::into_inner) = index;
    }

    fn save(&self) {
        let index = self.index.read().unwrap_or_else(PoisonError::into_inner);
        if let Some(index) = index.as_ref() {
            // This crate has no logging dependency.
            if let Err(error) = index.save(&self.file) {
                eprintln!("warning: the name index could not be saved: {error}");
            }
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Folder {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Folder {
    fn stop(mut self, discard: bool) {
        self.shared.discard.store(discard, Ordering::Relaxed);
        self.shared.cancellation.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        if discard {
            discard_files(&self.shared.file);
        }
    }
}

struct Chosen {
    settings: NameIndexSettings,
    folders: Vec<Folder>,
}

/// The name indexes of the chosen folders, kept in `storage`.
pub struct NameIndexes {
    storage: PathBuf,
    chosen: Mutex<Chosen>,
    /// One change of the choice at a time, without holding `chosen` while threads stop.
    configuring: Mutex<()>,
    on: AtomicBool,
}

impl NameIndexes {
    /// Takes up the folders chosen earlier; with none, nothing runs and nothing is written.
    #[must_use]
    pub fn open(storage: PathBuf) -> Self {
        let settings: NameIndexSettings = std::fs::read(storage.join(SETTINGS_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let folders = settings
            .folders
            .iter()
            .map(|root| start(&storage, root, &settings.excluded))
            .collect();
        Self {
            storage,
            on: AtomicBool::new(!settings.folders.is_empty()),
            chosen: Mutex::new(Chosen { settings, folders }),
            configuring: Mutex::new(()),
        }
    }

    /// What is chosen now.
    #[must_use]
    pub fn settings(&self) -> NameIndexSettings {
        lock(&self.chosen).settings.clone()
    }

    /// Chooses the folders and exclusions. Indexes of folders no longer chosen are deleted; a
    /// change of exclusions rebuilds them all.
    ///
    /// # Errors
    /// A folder is not a readable directory, or the choice cannot be saved.
    pub fn configure(&self, mut wanted: NameIndexSettings) -> Result<(), NameIndexError> {
        let _configuring = lock(&self.configuring);
        let before = self.settings();
        for folder in &mut wanted.folders {
            // Already chosen ones may be unplugged just now.
            if !before.folders.contains(folder) {
                // The watcher reports canonical paths.
                *folder = std::fs::canonicalize(&*folder)?;
                std::fs::read_dir(&*folder)?;
            }
        }
        wanted.folders.sort();
        wanted.folders.dedup();
        wanted
            .excluded
            .retain(|name| !name.is_empty() && !name.contains('/'));
        std::fs::create_dir_all(&self.storage)?;
        std::fs::write(
            self.storage.join(SETTINGS_FILE),
            serde_json::to_vec_pretty(&wanted).map_err(std::io::Error::other)?,
        )?;
        let rebuild = before.excluded != wanted.excluded;
        // A failed folder is tried again.
        let (kept, dropped): (Vec<Folder>, Vec<Folder>) =
            std::mem::take(&mut lock(&self.chosen).folders)
                .into_iter()
                .partition(|folder| {
                    !rebuild
                        && wanted.folders.contains(&folder.shared.root)
                        && !matches!(*lock(&folder.shared.state), FolderState::Failed(_))
                });
        for folder in dropped {
            let unwanted = rebuild || !wanted.folders.contains(&folder.shared.root);
            folder.stop(unwanted);
        }
        let mut chosen = lock(&self.chosen);
        chosen.folders = kept;
        for root in &wanted.folders {
            if !chosen.folders.iter().any(|it| &it.shared.root == root) {
                let folder = start(&self.storage, root, &wanted.excluded);
                chosen.folders.push(folder);
            }
        }
        self.on.store(!wanted.folders.is_empty(), Ordering::Relaxed);
        chosen.settings = wanted;
        Ok(())
    }

    /// Where each chosen folder stands.
    #[must_use]
    pub fn status(&self) -> Vec<FolderStatus> {
        lock(&self.chosen)
            .folders
            .iter()
            .map(|folder| {
                let shared = &folder.shared;
                FolderStatus {
                    root: shared.root.clone(),
                    state: lock(&shared.state).clone(),
                    entries: shared.count.load(Ordering::Relaxed),
                    bytes: std::fs::metadata(&shared.file).map_or(0, |saved| saved.len()),
                }
            })
            .collect()
    }
}

impl Drop for NameIndexes {
    fn drop(&mut self) {
        for folder in std::mem::take(&mut lock(&self.chosen).folders) {
            folder.stop(false);
        }
    }
}

impl SearchAcceleration for NameIndexes {
    fn capabilities(&self) -> SearchAccelerationCapabilities {
        if !self.on.load(Ordering::Relaxed) {
            return SearchAccelerationCapabilities::default();
        }
        SearchAccelerationCapabilities {
            supported_predicates: vec![
                SearchAccelerationPredicate::NameSubstring,
                SearchAccelerationPredicate::CaseSensitiveNameSubstring,
            ],
            supported_scopes: vec![SearchAccelerationScope::RecursiveDirectory],
        }
    }

    fn search(
        &self,
        request: &SearchAccelerationRequest,
        cancellation: &CancellationToken,
    ) -> Result<Vec<SearchAccelerationResult>, SearchAccelerationError> {
        let under = std::fs::canonicalize(request.root.as_path())
            .map_err(|error| SearchAccelerationError::Unavailable(error.to_string()))?;
        let folders: Vec<Arc<Shared>> = lock(&self.chosen)
            .folders
            .iter()
            .map(|folder| folder.shared.clone())
            .filter(|shared| under.starts_with(&shared.root))
            .collect();
        for shared in folders {
            let index = match shared.index.try_read() {
                Ok(index) => index,
                Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
                // Being brought up to date: a walk is better than waiting.
                Err(TryLockError::WouldBlock) => continue,
            };
            let Some(index) = index.as_ref() else {
                continue;
            };
            match index.search(&under, &request.name, request.case_sensitive, cancellation) {
                Ok(Some(paths)) => {
                    return paths
                        .iter()
                        .map(|path| {
                            Ok(SearchAccelerationResult {
                                path: LocalPathReference::new(path)?,
                                is_alias: false,
                                is_listed_link: path.is_symlink(),
                            })
                        })
                        .collect();
                }
                Ok(None) => {}
                Err(_) => return Err(SearchAccelerationError::Cancelled),
            }
        }
        Err(SearchAccelerationError::Unsupported)
    }
}

fn start(storage: &Path, root: &Path, excluded: &[String]) -> Folder {
    // FNV-1a: a file name that stays the same across releases.
    let hash = root
        .as_os_str()
        .as_encoded_bytes()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, &byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    let shared = Arc::new(Shared {
        root: root.to_path_buf(),
        file: storage.join(format!("{hash:016x}.names")),
        index: RwLock::new(None),
        state: Mutex::new(FolderState::Building),
        count: AtomicUsize::new(0),
        cancellation: CancellationToken::new(),
        discard: AtomicBool::new(false),
    });
    let excluded = excluded.to_vec();
    let thread = std::thread::Builder::new()
        .name("name-index".into())
        .spawn({
            let shared = shared.clone();
            move || follow(&shared, &excluded)
        });
    let thread = match thread {
        Ok(thread) => Some(thread),
        Err(error) => {
            shared.set(FolderState::Failed(error.to_string()));
            None
        }
    };
    Folder { shared, thread }
}

/// Removes a saved index, with what an interrupted save left beside it.
fn discard_files(file: &Path) {
    let _ = std::fs::remove_file(file);
    let (Some(folder), Some(stem)) = (file.parent(), file.file_stem()) else {
        return;
    };
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry
            .file_name()
            .as_encoded_bytes()
            .starts_with(stem.as_encoded_bytes())
        {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn follow(shared: &Shared, excluded: &[String]) {
    if network::is_network(&shared.root) {
        return shared.set(FolderState::Failed(
            "a folder on a network drive is not indexed: changes made elsewhere cannot be followed"
                .into(),
        ));
    }
    let (sender, events) = channel();
    // A link out of the folder is listed as a link, so its target needs no watching.
    let config = notify::Config::default().with_follow_symlinks(false);
    let watched = notify::RecommendedWatcher::new(sender, config).and_then(|mut watcher| {
        watcher.watch(&shared.root, RecursiveMode::Recursive)?;
        Ok(watcher)
    });
    let _watcher = match watched {
        Ok(watcher) => watcher,
        Err(error) => {
            return shared.set(FolderState::Failed(format!(
                "changes in this folder cannot be followed: {error}"
            )));
        }
    };
    // A saved index only needs the folders changed since; anything else is walked anew.
    let loaded = NameIndex::load(&shared.file)
        .ok()
        .filter(|index| index.root == shared.root && index.excluded == excluded)
        .and_then(|mut index| {
            index.catch_up(&shared.cancellation).ok()?;
            Some(index)
        });
    let built = match loaded {
        Some(index) => Ok(index),
        None => NameIndex::build(&shared.root, excluded, &shared.cancellation),
    };
    match built {
        Ok(index) => {
            shared.publish(Some(index));
            shared.save();
            shared.set(FolderState::Ready);
        }
        Err(NameIndexError::Cancelled) => return,
        Err(error) => return shared.set(FolderState::Failed(error.to_string())),
    }
    match apply_changes(shared, &events) {
        Ok(applied_in_full) => {
            // Half applied, the earlier saved file is the consistent one.
            if applied_in_full && !shared.discard.load(Ordering::Relaxed) {
                shared.save();
            }
        }
        Err(reason) => {
            // Changes were missed: it must not answer any more.
            shared.publish(None);
            shared.set(FolderState::Failed(reason));
        }
    }
}

/// What the events since the last round changed.
#[derive(Default)]
struct Changes {
    /// Folders whose list of names changed.
    folders: BTreeSet<PathBuf>,
    /// Paths something was renamed to or from.
    renamed: BTreeSet<PathBuf>,
    missed: bool,
}

/// Applies what the watcher reports until cancelled; `false` when a change was left half done.
fn apply_changes(
    shared: &Shared,
    events: &Receiver<notify::Result<notify::Event>>,
) -> Result<bool, String> {
    let mut saved_at = Instant::now();
    let mut unsaved = false;
    while !shared.cancellation.is_cancelled() {
        let mut changes = Changes::default();
        match events.recv_timeout(SETTLE) {
            Ok(first) => {
                note(first, &mut changes)?;
                std::thread::sleep(SETTLE);
                for event in events.try_iter() {
                    note(event, &mut changes)?;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err("the watcher stopped".into()),
        }
        if changes.missed || !changes.folders.is_empty() {
            if !shared.root.is_dir() {
                return Err("the folder is no longer there".into());
            }
            let mut index = shared.index.write().unwrap_or_else(PoisonError::into_inner);
            let Some(index) = index.as_mut() else {
                return Ok(false);
            };
            for path in &changes.renamed {
                index.forget(path);
            }
            // Parents sort before their children, so a new folder is walked once.
            let mut applied = changes
                .folders
                .iter()
                .try_for_each(|folder| index.refresh(folder, &shared.cancellation));
            if applied.is_ok() && changes.missed {
                applied = index.catch_up(&shared.cancellation);
            }
            if applied.is_err() {
                return Ok(false);
            }
            index.compact_if_sparse();
            shared.count.store(index.len(), Ordering::Relaxed);
            unsaved = true;
        }
        if unsaved && saved_at.elapsed() >= SAVE_EVERY {
            shared.save();
            saved_at = Instant::now();
            unsaved = false;
        }
    }
    Ok(true)
}

/// Adds what an event changed.
fn note(event: notify::Result<notify::Event>, changes: &mut Changes) -> Result<(), String> {
    let event = event.map_err(|error| format!("changes can no longer be followed: {error}"))?;
    changes.missed |= event.attrs.flag() == Some(Flag::Rescan);
    if matches!(event.kind, EventKind::Modify(ModifyKind::Name(_))) {
        changes.renamed.extend(event.paths.iter().cloned());
    }
    // Writing to a file changes no name.
    if !matches!(
        event.kind,
        EventKind::Access(_) | EventKind::Modify(ModifyKind::Data(_) | ModifyKind::Metadata(_))
    ) {
        changes.folders.extend(
            event
                .paths
                .iter()
                .filter_map(|path| path.parent())
                .map(Path::to_path_buf),
        );
    }
    Ok(())
}

mod network;

#[cfg(test)]
mod tests;
