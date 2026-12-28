//! The operation that applies a note rename (task 0531): the file is renamed and the links are
//! rewritten together, or nothing changes. Each rewritten note is first copied to a hidden backup
//! folder, which is what undo puts back and what is left when a failed change cannot be taken back.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use fm_domain::{EntryId, EntryKind, Location};
use fm_operations::{
    ConflictResolution, ExecutionError, ExecutionOutcome, Operation, OperationExecutor,
    OperationPlan, OperationProgressReporter, OperationUndo, PauseToken, PlanItem, RewrittenFile,
    UndoAction, UndoPlan,
};
use fm_vfs::{EntryRef, FileSystemProvider, ProviderRegistry, RemoveOptions};
use tokio_util::sync::CancellationToken;

use super::rename::{NoteRenamePlan, content_hash};
use super::store::{MAX_NOTE_BYTES, NotesStore, name_taken};
use super::write::{create_file, replace_file};
use crate::files::file_editor::touch;
use crate::media::image_metadata_edit::{read_all, replace_content};
use crate::operations::operation_planner::fingerprint::fingerprint;

/// Hidden folder of the notes folder holding the text from before a rename.
const BACKUP_FOLDER: &str = ".procyon-backups";
/// Backups older than this are removed: the operation history, and with it undo, is gone sooner.
const BACKUP_RETENTION: Duration = Duration::from_secs(45 * 24 * 60 * 60);

/// A note this operation rewrote.
struct Rewritten {
    location: Location,
    backup: Location,
}

pub(crate) struct NoteRenameExecutor {
    providers: ProviderRegistry,
    plan: NoteRenamePlan,
    rewritten: Mutex<Vec<Rewritten>>,
}

impl NoteRenameExecutor {
    pub(crate) fn new(providers: ProviderRegistry, plan: NoteRenamePlan) -> Self {
        Self {
            providers,
            plan,
            rewritten: Mutex::default(),
        }
    }

    async fn store(&self) -> Result<NotesStore, ExecutionError> {
        NotesStore::open(&self.providers, &self.plan.root)
            .await
            .map_err(failed)
    }

    /// The text of every note to rewrite, as previewed; an error when one changed.
    async fn originals(&self, store: &NotesStore) -> Result<Vec<String>, ExecutionError> {
        let mut originals = Vec::with_capacity(self.plan.rewrites.len());
        for rewrite in &self.plan.rewrites {
            let text = store
                .read_text(&rewrite.location, MAX_NOTE_BYTES, &rewrite.path)
                .await
                .map_err(failed)?;
            if content_hash(text.as_bytes()) != rewrite.before_hash {
                return Err(failed("a note changed since the preview"));
            }
            originals.push(text);
        }
        if name_taken(store.provider(), &self.plan.from, &self.plan.to).await {
            return Err(failed("the new name is taken"));
        }
        Ok(originals)
    }

    async fn apply(
        &self,
        store: &NotesStore,
        originals: &[String],
    ) -> Result<Vec<Rewritten>, ExecutionError> {
        let folder = store
            .ensure_folder(&self.plan.root, &[BACKUP_FOLDER])
            .await
            .map_err(failed)?;
        prune_backups(store, &folder).await;
        let mut rewritten = Vec::with_capacity(originals.len());
        let prepared = async {
            for (rewrite, original) in self.plan.rewrites.iter().zip(originals) {
                let backup = folder
                    .join(&uuid::Uuid::new_v4().to_string())
                    .map_err(failed)?;
                create_file(store, &folder, &backup, original.as_bytes())
                    .await
                    .map_err(failed)?;
                let location = if rewrite.path == self.plan.from_path {
                    self.plan.to.clone()
                } else {
                    rewrite.location.clone()
                };
                rewritten.push(Rewritten { location, backup });
            }
            self.rename(store, &self.plan.from, &self.plan.to).await
        }
        .await;
        if let Err(error) = prepared {
            discard_all(store, &rewritten).await;
            return Err(error);
        }
        for (index, rewrite) in self.plan.rewrites.iter().enumerate() {
            let replaced = replace_file(
                store,
                &rewritten[index].location,
                rewrite.before_hash,
                rewrite.text.as_bytes(),
            )
            .await;
            if let Err(error) = replaced {
                return Err(self
                    .roll_back(store, originals, &rewritten, index, failed(error))
                    .await);
            }
        }
        Ok(rewritten)
    }

    /// Puts back the first `replaced` notes and the name. The backups are removed only when all
    /// of that worked; otherwise the error says where the earlier text is.
    async fn roll_back(
        &self,
        store: &NotesStore,
        originals: &[String],
        rewritten: &[Rewritten],
        replaced: usize,
        cause: ExecutionError,
    ) -> ExecutionError {
        let mut complete = true;
        for done in 0..replaced {
            complete &= replace_file(
                store,
                &rewritten[done].location,
                content_hash(self.plan.rewrites[done].text.as_bytes()),
                originals[done].as_bytes(),
            )
            .await
            .is_ok();
        }
        complete &= self
            .rename(store, &self.plan.to, &self.plan.from)
            .await
            .is_ok();
        if complete {
            discard_all(store, rewritten).await;
            return cause;
        }
        let kept: Vec<String> = self
            .plan
            .rewrites
            .iter()
            .zip(rewritten)
            .map(|(rewrite, entry)| {
                let backup = entry.backup.name().unwrap_or_default();
                format!("{} in {BACKUP_FOLDER}/{backup}", rewrite.path)
            })
            .collect();
        failed(format!(
            "{cause}; not everything could be put back. The earlier text is kept in the notes \
             folder: {}",
            kept.join(", ")
        ))
    }

    async fn rename(
        &self,
        store: &NotesStore,
        from: &Location,
        to: &Location,
    ) -> Result<(), ExecutionError> {
        store
            .provider()
            .rename(&entry_of(from), to, CancellationToken::new())
            .await?;
        Ok(())
    }
}

fn failed(error: impl std::fmt::Display) -> ExecutionError {
    ExecutionError::Failed(error.to_string())
}

fn entry_of(location: &Location) -> EntryRef {
    EntryRef {
        id: EntryId::new(),
        location: location.clone(),
    }
}

async fn discard(provider: &Arc<dyn FileSystemProvider>, backup: &Location) {
    let _ = provider
        .remove(
            &entry_of(backup),
            RemoveOptions {
                recursive: false,
                use_trash: false,
            },
            CancellationToken::new(),
        )
        .await;
}

async fn discard_all(store: &NotesStore, rewritten: &[Rewritten]) {
    for entry in rewritten {
        discard(store.provider(), &entry.backup).await;
    }
}

/// Removes backups too old for any undo. Only files named as this operation names them.
async fn prune_backups(store: &NotesStore, folder: &Location) {
    let cutoff = chrono::Utc::now() - BACKUP_RETENTION;
    for entry in store.list_all(folder, &CancellationToken::new()).await {
        if entry.kind == EntryKind::File
            && uuid::Uuid::parse_str(&entry.name).is_ok()
            && entry.modified_at.is_some_and(|modified| modified < cutoff)
            && let Ok(location) = folder.join(&entry.name)
        {
            discard(store.provider(), &location).await;
        }
    }
}

#[async_trait]
impl OperationExecutor for NoteRenameExecutor {
    async fn plan(
        &self,
        operation: &Operation,
        _cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        let store = self.store().await?;
        self.originals(&store).await?;
        let entry = operation
            .sources
            .first()
            .cloned()
            .ok_or_else(|| failed("rename source is missing"))?;
        Ok(OperationPlan::new(vec![PlanItem::new(entry, 0)]))
    }

    async fn execute(
        &self,
        _operation: &Operation,
        _item: &PlanItem,
        _resolution: Option<ConflictResolution>,
        _progress: &dyn OperationProgressReporter,
        _pause: &PauseToken,
        _cancellation: &CancellationToken,
    ) -> Result<ExecutionOutcome, ExecutionError> {
        // Not cancellable half-way: the whole change is a few small files.
        let store = self.store().await?;
        let originals = self.originals(&store).await?;
        let rewritten = self.apply(&store, &originals).await?;
        *self
            .rewritten
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = rewritten;
        Ok(ExecutionOutcome::Completed)
    }

    async fn cleanup_partial(&self, _operation: &Operation) -> Result<(), ExecutionError> {
        Ok(())
    }

    async fn undo_evidence(
        &self,
        _operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationUndo, ExecutionError> {
        let rewritten: Vec<(Location, Location)> = self
            .rewritten
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|entry| (entry.location.clone(), entry.backup.clone()))
            .collect();
        let provider = self.providers.resolve(&self.plan.to)?;
        let current = fingerprint(&provider, &self.plan.to, cancellation).await?;
        let mut rewrites = Vec::with_capacity(rewritten.len());
        for (location, backup) in rewritten {
            rewrites.push(RewrittenFile {
                current: fingerprint(&provider, &location, cancellation).await?,
                backup,
            });
        }
        Ok(OperationUndo::available(UndoPlan {
            actions: vec![UndoAction::RestoreNoteRename {
                original: self.plan.from.clone(),
                current,
                rewrites,
            }],
        }))
    }
}

/// Puts the rewritten notes back and moves the renamed one home. The caller has verified that
/// each is as the rename left it or already put back, and that the old name is free. A note that
/// already holds its earlier text is left alone, so a run that stopped half way can be repeated.
pub(crate) async fn undo_note_rename(
    providers: &ProviderRegistry,
    original: &Location,
    current: &EntryRef,
    rewrites: &[RewrittenFile],
    cancellation: &CancellationToken,
) -> Result<(), ExecutionError> {
    let provider = providers.resolve(original)?;
    let mut restored = Vec::with_capacity(rewrites.len());
    for rewrite in rewrites {
        let bytes = read_all(&provider, &entry_of(&rewrite.backup), cancellation).await?;
        restored.push(bytes);
    }
    for (rewrite, bytes) in rewrites.iter().zip(&restored) {
        if read_all(&provider, &rewrite.current.entry, cancellation).await? == *bytes {
            continue;
        }
        let slot = Mutex::new(None);
        replace_content(
            &provider,
            &rewrite.current.entry,
            bytes,
            &slot,
            cancellation,
        )
        .await?;
        touch(&provider, &rewrite.current.entry.location).await;
    }
    provider
        .rename(current, original, cancellation.clone())
        .await?;
    for rewrite in rewrites {
        discard(&provider, &rewrite.backup).await;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
