//! Checkpoints and rewind (task 0397): every turn keeps the files the agent changed, as they were
//! before, so the person can undo what the agent did back to an earlier question.
//!
//! A rewind never overwrites later work silently. A file is restored only while it still has the
//! text the agent left in it; if it was edited since, the rewind reports the conflict and writes
//! nothing, unless the caller forces it.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::change::{FileChange, fingerprint};

/// One file as the agent changed it within a turn: the text it had before the turn's first change
/// to it, and the fingerprint of what the agent left.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSnapshot {
    /// The file relative to the working folder, as the tools named it.
    pub path: String,
    /// The text before; `None` when the agent created the file.
    pub before_text: Option<String>,
    /// Fingerprint of the text the agent left in the file.
    pub after: u64,
    /// The agent left the file removed (`after` is then not a file's text).
    #[serde(default)]
    pub deleted: bool,
}

/// What one turn changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkpoint {
    /// The turn's position in the session: 0 for the first question.
    pub turn: usize,
    /// The question the turn answered.
    pub question: String,
    /// The files it changed.
    pub files: Vec<FileSnapshot>,
}

/// The checkpoints of one conversation or session. Serialisable, so a host can save it with the
/// session and resume it (see [`to_json`](Self::to_json)).
#[derive(Debug, Default)]
pub struct CheckpointLog {
    turns: Mutex<Vec<Checkpoint>>,
    /// Turns begun so far, which survives [`forget_from`](Self::forget_from) so a turn number is
    /// never reused.
    next: Mutex<usize>,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    turns: Vec<Checkpoint>,
    next: usize,
}

/// Most turns a log keeps; the oldest go first.
pub const MAX_CHECKPOINT_TURNS: usize = 50;

/// Most bytes of earlier file text a log keeps; the oldest turns go first.
pub const MAX_CHECKPOINT_BYTES: usize = 16 * 1024 * 1024;

impl CheckpointLog {
    /// An empty log.
    pub fn new() -> Self {
        Self::default()
    }

    fn turns(&self) -> MutexGuard<'_, Vec<Checkpoint>> {
        self.turns.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts the checkpoint of a new turn; returns its number.
    pub fn begin_turn(&self, question: &str) -> usize {
        let mut next = self.next.lock().unwrap_or_else(PoisonError::into_inner);
        let turn = *next;
        *next += 1;
        let mut turns = self.turns();
        turns.push(Checkpoint {
            turn,
            question: question.to_owned(),
            files: Vec::new(),
        });
        // A log the person never undoes must not grow without bound, in memory or on disk.
        let size = |turns: &[Checkpoint]| -> usize {
            turns
                .iter()
                .flat_map(|checkpoint| &checkpoint.files)
                .filter_map(|file| file.before_text.as_ref())
                .map(String::len)
                .sum()
        };
        while turns.len() > 1
            && (turns.len() > MAX_CHECKPOINT_TURNS || size(&turns) > MAX_CHECKPOINT_BYTES)
        {
            turns.remove(0);
        }
        turn
    }

    /// Whether any turn changed a file, so there is something worth saving.
    pub fn has_changes(&self) -> bool {
        self.turns()
            .iter()
            .any(|checkpoint| !checkpoint.files.is_empty())
    }

    /// Records a change made in the current turn. The first change to a file in a turn keeps its
    /// earlier text; later ones only move what the agent left.
    pub fn record(&self, change: &FileChange) {
        let mut turns = self.turns();
        let Some(current) = turns.last_mut() else {
            return;
        };
        match current
            .files
            .iter_mut()
            .find(|file| file.path == change.path)
        {
            Some(file) => {
                file.after = change.after;
                file.deleted = change.deleted;
            }
            None => current.files.push(FileSnapshot {
                path: change.path.clone(),
                before_text: change.before_text.clone(),
                after: change.after,
                deleted: change.deleted,
            }),
        }
    }

    /// The checkpoints, oldest first.
    pub fn checkpoints(&self) -> Vec<Checkpoint> {
        self.turns().clone()
    }

    /// What undoing every change from `turn` on takes: per file, the text before its first change
    /// at or after `turn` and what the agent left last.
    pub fn plan(&self, turn: usize) -> Vec<FileSnapshot> {
        let mut merged: BTreeMap<String, FileSnapshot> = BTreeMap::new();
        for checkpoint in self.turns().iter().filter(|c| c.turn >= turn) {
            for file in &checkpoint.files {
                merged
                    .entry(file.path.clone())
                    .and_modify(|known| {
                        known.after = file.after;
                        known.deleted = file.deleted;
                    })
                    .or_insert_with(|| file.clone());
            }
        }
        merged.into_values().collect()
    }

    /// Drops the checkpoints from `turn` on, once they are undone.
    pub fn forget_from(&self, turn: usize) {
        self.turns().retain(|checkpoint| checkpoint.turn < turn);
    }

    /// The log as JSON, for saving with the session.
    pub fn to_json(&self) -> String {
        let next = *self.next.lock().unwrap_or_else(PoisonError::into_inner);
        let saved = Saved {
            turns: self.checkpoints(),
            next,
        };
        serde_json::to_string(&saved).unwrap_or_default()
    }

    /// A log resumed from [`to_json`](Self::to_json); `None` when the text is not one.
    pub fn from_json(json: &str) -> Option<Self> {
        let saved: Saved = serde_json::from_str(json).ok()?;
        Some(Self {
            turns: Mutex::new(saved.turns),
            next: Mutex::new(saved.next),
        })
    }
}

/// The files a rewind reads and writes: the host's working folder.
#[async_trait]
pub trait RewindFiles: Send + Sync {
    /// The file's text now; `None` when it does not exist.
    async fn read(&self, path: &str) -> Result<Option<String>, String>;
    /// Writes the file, creating it if needed.
    async fn write(&self, path: &str, text: &str) -> Result<(), String>;
    /// Removes the file.
    async fn remove(&self, path: &str) -> Result<(), String>;
}

/// A file a rewind would not touch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewindConflict {
    /// The file.
    pub path: String,
    /// Why, worded for the person.
    pub reason: String,
}

/// What a rewind did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RewindReport {
    /// Files put back to their earlier text.
    pub restored: Vec<String>,
    /// Files the agent created that are gone again.
    pub removed: Vec<String>,
    /// Files left alone because they changed since (nothing is written then, unless forced).
    pub conflicts: Vec<RewindConflict>,
    /// Files that could not be written, with the reason.
    pub failed: Vec<RewindConflict>,
}

impl RewindReport {
    /// Whether every file was handled.
    pub fn is_complete(&self) -> bool {
        self.conflicts.is_empty() && self.failed.is_empty()
    }
}

/// Undoes the agent's file changes from `turn` on. Without `force`, a file edited since the agent
/// left it is a conflict, and then nothing at all is written, so the rewind is all or nothing;
/// with `force` such files are overwritten too. The checkpoints from `turn` on are dropped once
/// every file was handled.
pub async fn rewind(
    log: &CheckpointLog,
    files: &dyn RewindFiles,
    turn: usize,
    force: bool,
) -> RewindReport {
    let plan = log.plan(turn);
    let mut report = RewindReport::default();
    let mut work = Vec::new();
    for snapshot in &plan {
        let now = match files.read(&snapshot.path).await {
            Ok(now) => now,
            Err(reason) => {
                report.conflicts.push(RewindConflict {
                    path: snapshot.path.clone(),
                    reason,
                });
                continue;
            }
        };
        // A file the agent removed is untouched while it is still gone.
        let untouched = if snapshot.deleted {
            now.is_none()
        } else {
            now.as_deref().map(fingerprint) == Some(snapshot.after)
        };
        let gone_and_created = now.is_none() && snapshot.before_text.is_none();
        if !untouched && !gone_and_created {
            report.conflicts.push(RewindConflict {
                path: snapshot.path.clone(),
                reason: if now.is_none() {
                    "the file was removed since".to_owned()
                } else if snapshot.deleted {
                    "a file was created at this path since the agent removed it".to_owned()
                } else {
                    "the file changed since the agent left it".to_owned()
                },
            });
            continue;
        }
        work.push((snapshot, now.is_some()));
    }
    if !report.conflicts.is_empty() && !force {
        return report;
    }
    if force {
        // Conflicts are overwritten: handle every file, whatever it holds now.
        report.conflicts.clear();
        work = Vec::new();
        for snapshot in &plan {
            let exists = files.read(&snapshot.path).await.ok().flatten().is_some();
            work.push((snapshot, exists));
        }
    }
    for (snapshot, exists) in work {
        let done = match &snapshot.before_text {
            Some(text) => files.write(&snapshot.path, text).await.map(|()| false),
            None if exists => files.remove(&snapshot.path).await.map(|()| true),
            None => Ok(true),
        };
        match done {
            Ok(true) => report.removed.push(snapshot.path.clone()),
            Ok(false) => report.restored.push(snapshot.path.clone()),
            Err(reason) => report.failed.push(RewindConflict {
                path: snapshot.path.clone(),
                reason,
            }),
        }
    }
    if report.is_complete() {
        log.forget_from(turn);
    }
    report
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[derive(Default)]
    struct Memory(Mutex<HashMap<String, String>>);

    impl Memory {
        fn with(files: &[(&str, &str)]) -> Self {
            Self(Mutex::new(
                files
                    .iter()
                    .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
                    .collect(),
            ))
        }
        fn get(&self, path: &str) -> Option<String> {
            self.0.lock().unwrap().get(path).cloned()
        }
    }

    #[async_trait]
    impl RewindFiles for Memory {
        async fn read(&self, path: &str) -> Result<Option<String>, String> {
            Ok(self.get(path))
        }
        async fn write(&self, path: &str, text: &str) -> Result<(), String> {
            self.0
                .lock()
                .unwrap()
                .insert(path.to_owned(), text.to_owned());
            Ok(())
        }
        async fn remove(&self, path: &str) -> Result<(), String> {
            self.0.lock().unwrap().remove(path);
            Ok(())
        }
    }

    /// Two turns: turn 0 edits a.md (v1 -> v2) and creates new.md; turn 1 edits a.md (v2 -> v3).
    fn history() -> (CheckpointLog, Memory) {
        let log = CheckpointLog::new();
        log.begin_turn("first");
        log.record(&FileChange::between("a.md", Some("v1"), "v2"));
        log.record(&FileChange::between("new.md", None, "fresh"));
        log.begin_turn("second");
        log.record(&FileChange::between("a.md", Some("v2"), "v3"));
        (log, Memory::with(&[("a.md", "v3"), ("new.md", "fresh")]))
    }

    #[tokio::test]
    async fn rewinding_to_a_turn_restores_the_text_before_it() {
        let (log, files) = history();
        let report = rewind(&log, &files, 1, false).await;
        assert_eq!(report.restored, ["a.md"]);
        assert_eq!(files.get("a.md").as_deref(), Some("v2"));
        assert_eq!(files.get("new.md").as_deref(), Some("fresh"));
        assert_eq!(log.checkpoints().len(), 1);

        let report = rewind(&log, &files, 0, false).await;
        assert!(report.is_complete());
        assert_eq!(files.get("a.md").as_deref(), Some("v1"));
        assert_eq!(files.get("new.md"), None);
        assert_eq!(report.removed, ["new.md"]);
        assert!(log.checkpoints().is_empty());
    }

    #[tokio::test]
    async fn a_file_edited_since_is_a_conflict_and_nothing_is_written() {
        let (log, files) = history();
        files.write("a.md", "my own edit").await.unwrap();
        let report = rewind(&log, &files, 0, false).await;
        assert_eq!(report.conflicts.len(), 1);
        assert_eq!(report.conflicts[0].path, "a.md");
        assert!(report.restored.is_empty() && report.removed.is_empty());
        // All or nothing: the untouched new.md stays too, and the log is kept.
        assert_eq!(files.get("new.md").as_deref(), Some("fresh"));
        assert_eq!(files.get("a.md").as_deref(), Some("my own edit"));
        assert_eq!(log.checkpoints().len(), 2);

        let forced = rewind(&log, &files, 0, true).await;
        assert!(forced.is_complete());
        assert_eq!(files.get("a.md").as_deref(), Some("v1"));
        assert_eq!(files.get("new.md"), None);
    }

    #[tokio::test]
    async fn a_file_the_agent_removed_comes_back_with_its_text() {
        let log = CheckpointLog::new();
        log.begin_turn("clean up");
        log.record(&FileChange::deletion("old.md", "keep me\n"));
        log.record(&FileChange::between("a.md", Some("v1"), "v2"));
        let files = Memory::with(&[("a.md", "v2")]);
        let report = rewind(&log, &files, 0, false).await;
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(report.restored, ["a.md", "old.md"]);
        assert_eq!(files.get("old.md").as_deref(), Some("keep me\n"));
        assert_eq!(files.get("a.md").as_deref(), Some("v1"));
    }

    #[tokio::test]
    async fn a_path_recreated_since_the_removal_is_a_conflict_until_forced() {
        let log = CheckpointLog::new();
        log.begin_turn("clean up");
        log.record(&FileChange::deletion("old.md", "original"));
        let files = Memory::with(&[("old.md", "someone wrote this")]);
        let report = rewind(&log, &files, 0, false).await;
        assert_eq!(report.conflicts.len(), 1);
        assert!(report.conflicts[0].reason.contains("created"), "{report:?}");
        assert_eq!(files.get("old.md").as_deref(), Some("someone wrote this"));
        let forced = rewind(&log, &files, 0, true).await;
        assert!(forced.is_complete());
        assert_eq!(files.get("old.md").as_deref(), Some("original"));
    }

    #[tokio::test]
    async fn removing_a_file_again_after_the_agent_wrote_it_back_is_one_net_change() {
        let log = CheckpointLog::new();
        log.begin_turn("remove");
        log.record(&FileChange::deletion("a.md", "v1"));
        log.begin_turn("write it again");
        log.record(&FileChange::between("a.md", None, "v2"));
        let files = Memory::with(&[("a.md", "v2")]);
        // Undoing both turns leaves the original text; undoing the second removes the new file.
        let second = rewind(&log, &files, 1, false).await;
        assert_eq!(second.removed, ["a.md"], "{second:?}");
        assert_eq!(files.get("a.md"), None);
        let first = rewind(&log, &files, 0, false).await;
        assert_eq!(first.restored, ["a.md"], "{first:?}");
        assert_eq!(files.get("a.md").as_deref(), Some("v1"));
    }

    #[tokio::test]
    async fn the_log_survives_saving_and_never_reuses_a_turn_number() {
        let (log, _) = history();
        log.forget_from(1);
        let resumed = CheckpointLog::from_json(&log.to_json()).unwrap();
        assert_eq!(resumed.checkpoints(), log.checkpoints());
        assert_eq!(resumed.begin_turn("third"), 2);
        assert!(CheckpointLog::from_json("nonsense").is_none());
    }

    #[test]
    fn an_old_log_is_trimmed_by_turns_and_by_size() {
        let log = CheckpointLog::new();
        for turn in 0..(MAX_CHECKPOINT_TURNS + 5) {
            log.begin_turn(&format!("q{turn}"));
        }
        let kept = log.checkpoints();
        assert_eq!(kept.len(), MAX_CHECKPOINT_TURNS);
        assert_eq!(
            kept[0].turn, 5,
            "the oldest went first, numbers are not reused"
        );
        assert!(!log.has_changes());

        let big = CheckpointLog::new();
        for turn in 0..3 {
            big.begin_turn("edit");
            big.record(&FileChange::between(
                "a.txt",
                Some(&"x".repeat(MAX_CHECKPOINT_BYTES / 2 + turn)),
                "new",
            ));
        }
        big.begin_turn("next");
        assert!(big.checkpoints().len() < 4, "{}", big.checkpoints().len());
        assert!(big.has_changes());
    }
}
