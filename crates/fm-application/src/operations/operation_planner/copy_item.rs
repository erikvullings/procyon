//! Executing one copy item: conflicts, resume from partials (task 0303), streaming
//! and verification (task 0302).
//!
//! Locks: uses the `CopyExecutor` locks declared in `copy`; owns none of its own.

use std::sync::atomic::Ordering;

use fm_domain::{EntryId, EntryKind, Location};
use fm_operations::{
    ConflictResolution, EntryFingerprint, ExecutionError, ExecutionOutcome, Operation,
    OperationProgressReporter, PauseToken, PlanItem, journal::SourceRevision,
};
use fm_vfs::{
    CarryOptions, CopyCommitOptions, EntryRef, MetadataLoss, ProviderCapabilities, RemoveOptions,
    WriteOptions,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::conflicts::{conflict_error, copy_name, effective_resolution, resolution_by_comparison};
use super::copy::{CopyExecutor, PlannedCopyEntry};
use super::copy_compare::{CopyComparison, DigestCheck, check_copy_digest, compare_copy};
use super::errors::{copy_stream_error, execution_entry_error};
use super::transfer_plan::TransferStrategy;

impl CopyExecutor {
    /// Whether publishing into `destination` itself carries the source's times and permissions:
    /// only a copy between local files does. A remote server writes a new file, even when the
    /// source is on it too.
    pub(super) fn commit_carries_metadata(
        &self,
        destination: &Location,
    ) -> Result<bool, fm_vfs::VfsError> {
        Ok(self.transfer.same_endpoint
            && destination.provider_id.as_str() == "local"
            && self
                .destination_provider
                .capabilities_for(destination)?
                .contains(ProviderCapabilities::SET_TIMESTAMPS))
    }

    /// Gives a copy that crossed providers the source's modification time (task 0494).
    ///
    /// Within one provider the commit already carries the metadata. Between two, the time is
    /// expressible almost everywhere, and without it every later sync or "keep newer" sees all
    /// files as changed. A destination that cannot set it keeps the time it assigned; any other
    /// failure is logged and never fails the copy, which is complete and published.
    pub(super) async fn keep_modified_time(
        &self,
        source: &EntryRef,
        published: &EntryRef,
        cancellation: &CancellationToken,
    ) -> Option<fm_operations::OperationEntryError> {
        let kept = async {
            let summary = self
                .source_provider
                .inspect(source, cancellation.clone())
                .await?;
            let Some(modified_at) = summary.modified_at else {
                return Ok(());
            };
            self.destination_provider
                .set_modified_time(published, modified_at.timestamp(), cancellation.clone())
                .await
        };
        match kept.await {
            Ok(()) | Err(fm_vfs::VfsError::UnsupportedCapability { .. }) => None,
            // A cancelled operation says so itself; this is not a problem with the date.
            Err(fm_vfs::VfsError::Cancelled) => None,
            Err(error) => {
                let name = published.location.name().unwrap_or_default();
                Some(
                    fm_operations::OperationEntryError::new(
                        source.clone(),
                        format!(
                            "The copy of {name} is complete, but its modification time could not be kept: {error}"
                        ),
                    )
                    .with_code(fm_operations::codes::entry_error::MODIFIED_TIME_NOT_KEPT)
                    .with_param("name", name)
                    .with_param("detail", error),
                )
            }
        }
    }

    /// The private partial was published or discarded; cleanup no longer owns it.
    fn forget_temporary(&self, temporary: &Location) {
        self.temporary
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(temporary);
    }

    async fn open_copy_source(
        &self,
        entry: &EntryRef,
        cancellation: &CancellationToken,
    ) -> Result<fm_vfs::ProviderReadStream, fm_vfs::VfsError> {
        if entry.location.provider_id.as_str() == "archive"
            && let Some(reader) = &self.archive_reader
            && let Some(stream) = reader.open(&entry.location, cancellation).await?
        {
            return Ok(stream);
        }
        self.source_provider
            .open_read(entry, cancellation.clone())
            .await
    }

    /// Puts back what streaming a copy within one provider lost (task 0494). The copy is
    /// complete whatever happens here: what is refused becomes a warning.
    pub(super) async fn carry_metadata(
        &self,
        source: &EntryRef,
        published: &EntryRef,
        options: CarryOptions,
        cancellation: &CancellationToken,
    ) -> Option<fm_operations::OperationEntryError> {
        match self
            .destination_provider
            .carry_metadata(source, published, options, cancellation.clone())
            .await
        {
            Ok(losses) => metadata_warning(source, published, &losses),
            Err(fm_vfs::VfsError::Cancelled) => None,
            Err(error) => metadata_warning(
                source,
                published,
                &[MetadataLoss {
                    item: "metadata".into(),
                    reason: error.to_string(),
                }],
            ),
        }
    }

    /// The source's size right now, where it can be told. An archive entry does not change, so
    /// its planned size serves without reading the archive's index again.
    async fn source_size(&self, item: &PlanItem, cancellation: &CancellationToken) -> Option<u64> {
        if item.entry.location.provider_id.as_str() == "archive" {
            return Some(item.bytes);
        }
        let identity = self
            .source_provider
            .identity(&item.entry, cancellation.clone())
            .await
            .ok();
        match identity {
            Some(identity) if identity.kind != EntryKind::File => None,
            Some(fm_vfs::FileIdentity {
                size: Some(size), ..
            }) => Some(size),
            // A listing may state no size where the server still answers for one (FTP `SIZE`).
            _ => self
                .source_provider
                .file_size(&item.entry, cancellation.clone())
                .await
                .ok(),
        }
    }

    /// Refuses a copy that holds less than its source, which a dropped connection that reads as
    /// the end of the file would otherwise publish, and a move would then delete the source.
    ///
    /// A source may change while it is read, so only less than it held both before and after is
    /// short: a growing log or a truncated file is not an error. A source that never states a
    /// size (an exported document) cannot be checked, which returns `false`.
    async fn check_complete(
        &self,
        item: &PlanItem,
        size_before: Option<u64>,
        copied: u64,
        cancellation: &CancellationToken,
    ) -> Result<bool, ExecutionError> {
        if size_before.is_some_and(|size| copied >= size) {
            return Ok(true);
        }
        let size_after = self.source_size(item, cancellation).await;
        let Some(expected) = size_before.into_iter().chain(size_after).min() else {
            return Ok(false);
        };
        if copied >= expected {
            return Ok(true);
        }
        Err(fm_vfs::VfsError::Io {
            message: format!("the transfer is incomplete: {copied} of {expected} bytes arrived"),
        }
        .into())
    }

    /// The provider-native copy of one file, with its bytes reported and its pause followed while
    /// it runs (task 0492): the copy runs on a blocking thread, so this polls its shared control
    /// a few times a second to forward progress and the operation's pause state.
    async fn server_side_copy_with_progress(
        &self,
        item: &PlanItem,
        temporary: &Location,
        progress: &dyn OperationProgressReporter,
        pause: &PauseToken,
        cancellation: &CancellationToken,
        control: std::sync::Arc<fm_vfs::CopyControl>,
    ) -> Result<(bool, Option<fm_vfs::CopyDigest>), ExecutionError> {
        let copy = self.source_provider.server_side_copy_controlled(
            &item.entry,
            temporary,
            cancellation.clone(),
            control.clone(),
        );
        tokio::pin!(copy);
        let mut tick = tokio::time::interval(std::time::Duration::from_millis(100));
        let result = loop {
            tokio::select! {
                result = &mut copy => break result,
                _ = tick.tick() => {
                    control.set_paused(pause.is_paused());
                    let new_bytes = control.take_new_bytes();
                    if new_bytes > 0 {
                        progress.report_bytes(new_bytes);
                    }
                }
            }
        };
        let remaining = control.take_new_bytes();
        if remaining > 0 {
            progress.report_bytes(remaining);
        }
        Ok((result?, control.digest()))
    }

    /// Runs one plan item (the body of [`fm_operations::OperationExecutor::execute`]).
    pub(super) async fn execute_item(
        &self,
        operation: &Operation,
        item: &PlanItem,
        resolution: Option<ConflictResolution>,
        progress: &dyn OperationProgressReporter,
        pause: &PauseToken,
        cancellation: &CancellationToken,
    ) -> Result<ExecutionOutcome, ExecutionError> {
        let mut planned = self
            .planned
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&item.entry.location.uri)
            .cloned()
            .ok_or_else(|| ExecutionError::Failed("copy plan entry is missing".into()))?;
        let destination_entry = EntryRef {
            id: EntryId::new(),
            location: planned.destination.clone(),
        };
        let mut reuse_destination_directory = false;
        let mut resume_in_place: Option<ResumedCopy> = None;
        let mut resolution = resolution;
        if let Ok(destination) = self
            .destination_provider
            .inspect(&destination_entry, cancellation.clone())
            .await
        {
            let source = self
                .source_provider
                .inspect(&planned.source, cancellation.clone())
                .await?;
            if source.kind != destination.kind {
                return Err(ExecutionError::from(fm_operations::CodedFailure::new(
                    fm_operations::codes::failure::KIND_MISMATCH,
                    "a file and directory cannot replace one another",
                )));
            }
            // A comparing policy merges folders and decides files from the two entries.
            resolution = if source.kind == EntryKind::Directory
                && matches!(
                    operation.conflict_policy,
                    fm_operations::ConflictPolicy::OverwriteOlder
                        | fm_operations::ConflictPolicy::OverwriteIfSizeDiffers
                ) {
                resolution.or(Some(ConflictResolution::Overwrite))
            } else {
                resolution_by_comparison(
                    operation.conflict_policy,
                    resolution,
                    &source,
                    &destination,
                )
            };
            let effective = effective_resolution(operation.conflict_policy, resolution);
            if matches!(
                effective,
                Some(
                    ConflictResolution::Overwrite
                        | ConflictResolution::RenameExisting
                        | ConflictResolution::Resume
                )
            ) {
                self.aliases
                    .ensure_distinct(
                        self.source_provider.as_ref(),
                        &planned.source,
                        self.destination_provider.as_ref(),
                        &planned.destination,
                        cancellation,
                    )
                    .await?;
            }
            match effective {
                None => return Err(conflict_error(&source, &destination)),
                // A skip-all policy skips existing files, not whole folders: their other
                // contents still arrive, which also lets a restart finish a folder.
                Some(ConflictResolution::Skip)
                    if operation.conflict_policy == fm_operations::ConflictPolicy::Skip
                        && source.kind == EntryKind::Directory =>
                {
                    reuse_destination_directory = true;
                }
                Some(ConflictResolution::Skip) => return Ok(ExecutionOutcome::Skipped),
                Some(ConflictResolution::Overwrite) => {
                    self.replaced_existing.store(true, Ordering::Release);
                    if planned.kind == EntryKind::Directory {
                        reuse_destination_directory = true;
                    }
                    if planned.kind != EntryKind::File && !reuse_destination_directory {
                        self.destination_provider
                            .remove(
                                &destination_entry,
                                RemoveOptions {
                                    recursive: planned.kind == EntryKind::Directory,
                                    use_trash: false,
                                },
                                cancellation.clone(),
                            )
                            .await?;
                    }
                }
                Some(ConflictResolution::RenameExisting) => {
                    let moved = self
                        .rename_existing(&destination_entry, cancellation)
                        .await?;
                    if planned.kind == EntryKind::File {
                        // A displaced file can be put back by undo; a folder cannot.
                        self.renamed_existing
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .push((destination_entry.location.clone(), moved));
                    } else {
                        self.replaced_existing.store(true, Ordering::Release);
                    }
                }
                Some(ConflictResolution::Resume) => {
                    resume_in_place = Some(
                        self.prove_resume_in_place(
                            &planned,
                            &destination_entry,
                            (&source, &destination),
                            progress,
                            pause,
                            cancellation,
                        )
                        .await?,
                    );
                }
                Some(ConflictResolution::RenameNew) => {
                    let renamed = self
                        .next_copy_destination(&planned.destination, cancellation)
                        .await?;
                    if planned.kind == EntryKind::Directory {
                        self.rebase_planned_destinations(&planned.destination, &renamed);
                    }
                    planned.destination = renamed;
                }
            }
        }
        let result = if reuse_destination_directory {
            Ok(ExecutionOutcome::Completed)
        } else if planned.kind == EntryKind::Directory {
            let parent = planned
                .destination
                .parent()
                .map_err(|error| ExecutionError::Failed(error.to_string()))?
                .ok_or_else(|| ExecutionError::Failed("copy destination has no parent".into()))?;
            let name = planned
                .destination
                .name()
                .map_err(|error| ExecutionError::Failed(error.to_string()))?;
            self.destination_provider
                .create_directory(&parent, &name, cancellation.clone())
                .await
                .map(|_| ExecutionOutcome::Completed)
                .map_err(ExecutionError::from)
        } else if planned.kind == EntryKind::Symlink {
            let copied = self
                .destination_provider
                .copy_symlink(&item.entry, &planned.destination, cancellation.clone())
                .await;
            if copied.is_ok() && operation.verify_transfer {
                // A link has no content of its own to compare (task 0302).
                progress.note_verification(fm_operations::VerificationOutcome::Skipped);
            }
            copied
                .map(|_| ExecutionOutcome::Completed)
                .map_err(ExecutionError::from)
        } else {
            let source_item = PlanItem::new(planned.source.clone(), item.bytes);
            self.copy_file(
                &source_item,
                &planned.destination,
                CopyFileOptions {
                    effective: effective_resolution(operation.conflict_policy, resolution),
                    verify: operation.verify_transfer,
                    keep_modified_times: operation.keep_modified_times,
                    carry: carry_options(operation),
                    resume_in_place,
                },
                progress,
                pause,
                cancellation,
            )
            .await
        };
        let outcome = match result {
            Err(error) if self.continue_on_error && !planned.is_root => Err(
                ExecutionError::warning(execution_entry_error(item.entry.clone(), &error)),
            ),
            other => other,
        };
        if matches!(&outcome, Ok(ExecutionOutcome::Completed))
            && !reuse_destination_directory
            && planned.kind != EntryKind::File
        {
            self.created_destinations
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push((planned.destination.clone(), None));
        }

        if outcome.is_ok() && planned.is_root {
            *self
                .completed_root_destination
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some(planned.destination);
        }
        outcome
    }

    fn rebase_planned_destinations(&self, old_root: &Location, new_root: &Location) {
        let rebase = |location: &Location| {
            // The folder itself and what is below it, not a sibling whose name starts alike.
            let suffix = location.uri.strip_prefix(&old_root.uri);
            suffix
                .filter(|suffix| suffix.is_empty() || suffix.starts_with('/'))
                .map(|suffix| {
                    Location::new(
                        location.provider_id.clone(),
                        format!("{}{suffix}", new_root.uri),
                    )
                })
        };
        for planned in self
            .planned
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values_mut()
        {
            if let Some(destination) = rebase(&planned.destination) {
                planned.destination = destination;
            }
        }
        for (_, destination) in self
            .directories
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter_mut()
        {
            if let Some(location) = rebase(&destination.location) {
                destination.location = location;
            }
        }
    }

    /// Proves the existing destination is the start of the source, so the rest can be appended
    /// to it in place (`Resume`, task 0510). When it is not (another file, longer than the
    /// source, unreadable, a provider that cannot append) nothing is changed: the reason is
    /// reported and the person is asked again.
    async fn prove_resume_in_place(
        &self,
        planned: &PlannedCopyEntry,
        destination_entry: &EntryRef,
        (source, destination): (&fm_domain::EntrySummary, &fm_domain::EntrySummary),
        progress: &dyn OperationProgressReporter,
        pause: &PauseToken,
        cancellation: &CancellationToken,
    ) -> Result<ResumedCopy, ExecutionError> {
        if planned.kind != EntryKind::File {
            return Err(ExecutionError::Failed("only a file can be resumed".into()));
        }
        let item = PlanItem::new(planned.source.clone(), source.size.unwrap_or(0));
        match self
            .prove_resume(&item, &destination_entry.location, pause, cancellation)
            .await?
        {
            Ok(offset) => {
                progress.note_resume(fm_operations::ResumeOutcome::Resumed { bytes: offset });
                Ok(ResumedCopy {
                    partial: destination_entry.location.clone(),
                    offset,
                })
            }
            Err(reason) => {
                if let Some(reason) = reason {
                    progress.note_resume(fm_operations::ResumeOutcome::FellBack(reason));
                }
                Err(conflict_error(source, destination))
            }
        }
    }

    /// Moves the existing destination to a free duplicate-style name so the new item can take its
    /// name (`RenameExisting`, task 0510). Undo is unavailable afterwards, as for an overwrite.
    pub(super) async fn rename_existing(
        &self,
        existing: &EntryRef,
        cancellation: &CancellationToken,
    ) -> Result<Location, ExecutionError> {
        let free = self
            .next_copy_destination(&existing.location, cancellation)
            .await?;
        self.destination_provider
            .rename(existing, &free, cancellation.clone())
            .await?;
        Ok(free)
    }

    pub(super) async fn next_copy_destination(
        &self,
        original: &Location,
        cancellation: &CancellationToken,
    ) -> Result<Location, ExecutionError> {
        let parent = original
            .parent()
            .map_err(|error| ExecutionError::Failed(error.to_string()))?
            .ok_or_else(|| ExecutionError::Failed("copy destination has no parent".into()))?;
        let name = original
            .name()
            .map_err(|error| ExecutionError::Failed(error.to_string()))?;
        for suffix in 1_u32.. {
            let candidate = parent
                .join(&copy_name(&name, suffix))
                .map_err(|error| ExecutionError::Failed(error.to_string()))?;
            let probe = EntryRef {
                id: EntryId::new(),
                location: candidate.clone(),
            };
            match self
                .destination_provider
                .inspect(&probe, cancellation.clone())
                .await
            {
                Err(fm_vfs::VfsError::NotFound { .. }) => return Ok(candidate),
                Ok(_) => {}
                Err(error) => return Err(error.into()),
            }
        }
        unreachable!("u32 suffix iterator is non-empty")
    }

    /// Removes the partial hinted for `item` when this copy is not going to use it.
    async fn discard_unused_hint(&self, item: &PlanItem) {
        if let Some(partial) = self.resume_hints.get(&item.entry.location)
            && let Err(error) = self
                .destination_provider
                .discard_copy(partial, CancellationToken::new())
                .await
            && !matches!(error, fm_vfs::VfsError::NotFound { .. })
        {
            tracing::warn!(%error, "an unused resume partial could not be removed");
        }
    }

    /// Tries to continue an interrupted upload from the private partial a previous run left for
    /// this source (task 0303). `Ok(None)` means copy from the start: there was no hint, or the
    /// hint could not be proven (the partial is then discarded and the reason recorded).
    async fn try_resume(
        &self,
        item: &PlanItem,
        progress: &dyn OperationProgressReporter,
        pause: &PauseToken,
        cancellation: &CancellationToken,
    ) -> Result<Option<ResumedCopy>, ExecutionError> {
        let Some(partial) = self.resume_hints.get(&item.entry.location).cloned() else {
            return Ok(None);
        };
        match self
            .prove_resume(item, &partial, pause, cancellation)
            .await?
        {
            Ok(offset) => {
                progress.note_resume(fm_operations::ResumeOutcome::Resumed { bytes: offset });
                Ok(Some(ResumedCopy { partial, offset }))
            }
            Err(reason) => {
                // Whatever is left there is not safe to build on: remove it and start over.
                match self
                    .destination_provider
                    .discard_copy(&partial, CancellationToken::new())
                    .await
                {
                    Ok(()) | Err(fm_vfs::VfsError::NotFound { .. }) => {}
                    Err(error) => {
                        tracing::warn!(%error, "an unprovable partial could not be removed");
                    }
                }
                if let Some(reason) = reason {
                    progress.note_resume(fm_operations::ResumeOutcome::FellBack(reason));
                }
                Ok(None)
            }
        }
    }

    /// Proves `partial` is the first `offset` bytes of the CURRENT source, and returns `offset`.
    ///
    /// Inner `Err(None)` is a silent fallback (an empty partial has nothing to continue);
    /// `Err(Some(reason))` is reported. The proof does not trust the journal: it checks that the
    /// provider can append, that the partial exists and is not longer than the source, and then
    /// compares the partial with the source byte for byte, so a partial left by a different job,
    /// replaced since, or written from an older version of the source is never extended.
    async fn prove_resume(
        &self,
        item: &PlanItem,
        partial: &Location,
        pause: &PauseToken,
        cancellation: &CancellationToken,
    ) -> Result<Result<u64, Option<fm_operations::ResumeFallback>>, ExecutionError> {
        use fm_operations::ResumeFallback as Why;
        // A failure to CHECK the partial is not evidence against it. A transient one (a dropped
        // connection) or a cancellation propagates, leaving a possibly-good partial in place for
        // the retry; only a permanent one gives up on resuming.
        let unproven = |error: fm_vfs::VfsError| -> Result<
            Result<u64, Option<fm_operations::ResumeFallback>>,
            ExecutionError,
        > {
            if matches!(error, fm_vfs::VfsError::Cancelled) || error.is_transient() {
                Err(error.into())
            } else {
                Ok(Err(Some(Why::Unverifiable)))
            }
        };
        let appendable = self
            .destination_provider
            .transfer_capabilities(partial)
            .is_ok_and(|capabilities| capabilities.random_write);
        if !appendable {
            return Ok(Err(Some(Why::Unverifiable)));
        }
        let partial_entry = EntryRef {
            id: EntryId::new(),
            location: partial.clone(),
        };
        let partial_size = match self
            .destination_provider
            .inspect(&partial_entry, cancellation.clone())
            .await
        {
            Ok(summary) => summary.size,
            Err(fm_vfs::VfsError::NotFound { .. }) => return Ok(Err(Some(Why::PartialGone))),
            Err(error) => return unproven(error),
        };
        let source_size = match self
            .source_provider
            .inspect(&item.entry, cancellation.clone())
            .await
        {
            Ok(summary) => summary.size,
            Err(fm_vfs::VfsError::NotFound { .. }) => return Ok(Err(Some(Why::SourceChanged))),
            Err(error) => return unproven(error),
        };
        let (Some(partial_size), Some(source_size)) = (partial_size, source_size) else {
            return Ok(Err(Some(Why::Unverifiable)));
        };
        if partial_size > source_size {
            return Ok(Err(Some(Why::SourceChanged)));
        }
        if partial_size == 0 {
            return Ok(Err(None));
        }
        match compare_copy(
            self.source_provider.as_ref(),
            &item.entry,
            self.destination_provider.as_ref(),
            &partial_entry,
            Some(partial_size),
            pause,
            cancellation,
        )
        .await
        {
            Ok(CopyComparison::Identical) => Ok(Ok(partial_size)),
            Ok(CopyComparison::Different { .. } | CopyComparison::DifferentUnlocated) => {
                Ok(Err(Some(Why::PartialMismatch)))
            }
            Ok(CopyComparison::Unreadable) => Ok(Err(Some(Why::Unverifiable))),
            Err(ExecutionError::Provider(error)) => unproven(error),
            Err(error) => Err(error),
        }
    }

    /// Whether the destination provider holds a hash of `copy` that equals the one computed from
    /// the streamed source (task 0495). Any doubt (no hash, another algorithm, an error) is
    /// `false`, so the caller reads the copy back instead.
    async fn provider_hash_matches(
        &self,
        copy: &Location,
        computed: &[fm_vfs::NativeHash],
        cancellation: &CancellationToken,
    ) -> bool {
        match self
            .destination_provider
            .native_hash(copy, cancellation.clone())
            .await
        {
            Ok(Some(reported)) => computed
                .iter()
                .any(|hash| hash.algorithm == reported.algorithm && hash.value == reported.value),
            _ => false,
        }
    }

    /// Whether the server, hashing what it stores now, finds source and copy equal. Stored hashes
    /// do not count: a server-side copy may carry over what was recorded at upload (task 0495).
    async fn server_hashes_match(
        &self,
        source: &Location,
        copy: &Location,
        cancellation: &CancellationToken,
    ) -> bool {
        let Ok(Some(expected)) = self
            .source_provider
            .compute_sha256_on_server(source, cancellation.clone())
            .await
        else {
            return false;
        };
        matches!(
            self.destination_provider
                .compute_sha256_on_server(copy, cancellation.clone())
                .await,
            Ok(Some(found)) if found == expected
        )
    }

    /// Opens the source after `resumed.offset` and the partial for appending at it, and counts
    /// the bytes that need not be sent again as already done.
    async fn open_resumed_streams(
        &self,
        item: &PlanItem,
        resumed: &ResumedCopy,
        progress: &dyn OperationProgressReporter,
        pause: &PauseToken,
        cancellation: &CancellationToken,
    ) -> Result<(fm_vfs::ProviderReadStream, fm_vfs::ProviderWriteStream), ExecutionError> {
        let reader = match self
            .source_provider
            .read_range(&item.entry, resumed.offset, None, cancellation.clone())
            .await
        {
            Ok(reader) => reader,
            Err(fm_vfs::VfsError::UnsupportedCapability { .. }) => {
                // The documented reduced-capability path: read and drop the already-sent prefix.
                let mut reader = self.open_copy_source(&item.entry, cancellation).await?;
                let mut skipped = 0_u64;
                let mut chunk = vec![0_u8; 128 * 1024];
                while skipped < resumed.offset {
                    pause.checkpoint().await;
                    if cancellation.is_cancelled() {
                        return Err(fm_vfs::VfsError::Cancelled.into());
                    }
                    let wanted =
                        usize::try_from((resumed.offset - skipped).min(chunk.len() as u64))
                            .unwrap_or(chunk.len());
                    let read = reader
                        .read(&mut chunk[..wanted])
                        .await
                        .map_err(copy_stream_error)?;
                    if read == 0 {
                        return Err(fm_vfs::VfsError::Io {
                            message: "source ended before the resume offset".into(),
                        }
                        .into());
                    }
                    skipped += read as u64;
                }
                reader
            }
            Err(error) => return Err(error.into()),
        };
        let writer = self
            .destination_provider
            .open_write_at(&resumed.partial, resumed.offset, cancellation.clone())
            .await?;
        progress.report_bytes(resumed.offset);
        Ok((reader, writer))
    }

    async fn copy_file(
        &self,
        item: &PlanItem,
        final_destination: &Location,
        options: CopyFileOptions,
        progress: &dyn OperationProgressReporter,
        pause: &PauseToken,
        cancellation: &CancellationToken,
    ) -> Result<ExecutionOutcome, ExecutionError> {
        let CopyFileOptions {
            effective,
            verify,
            keep_modified_times,
            carry,
            resume_in_place,
        } = options;
        let in_place = resume_in_place.is_some();
        let destination_directory = final_destination
            .parent()
            .map_err(|error| ExecutionError::Failed(error.to_string()))?
            .ok_or_else(|| ExecutionError::Failed("copy destination has no parent".into()))?;
        // Task 0303: continue an interrupted upload from its proven partial when there is one.
        let resumed = if resume_in_place.is_some() {
            resume_in_place
        } else if self.transfer.strategy == TransferStrategy::DirectStream {
            self.try_resume(item, progress, pause, cancellation).await?
        } else {
            // A hinted partial this copy will never continue (a provider-native copy streams
            // nothing) would otherwise stay behind with nothing referring to it.
            self.discard_unused_hint(item).await;
            None
        };
        // A resumed file is verified whatever the user chose: the prefix was proven against the
        // source a moment ago, but the source is re-read for the tail, and only the comparison
        // before publishing guarantees the two halves belong to one version of it.
        let verify = verify || resumed.is_some();
        let resumed_offset = resumed.as_ref().map_or(0, |resumed| resumed.offset);
        let temporary = match &resumed {
            Some(resumed) => resumed.partial.clone(),
            None => self
                .destination_directory
                .join(&format!(".fm-copy-{}", Uuid::new_v4()))
                .map_err(|error| ExecutionError::Failed(error.to_string()))?,
        };
        // The existing destination is not a private partial: it is never discarded on a failure.
        if !in_place {
            self.temporary
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(temporary.clone());
        }
        if progress.journaling() {
            // Task 0299: leave a record that owns this private partial and says
            // what the source looked like. A failed `stat` only costs the
            // revision; it never fails the copy.
            // Local sources are never resumed (a restart is always cheap and safe), so
            // only remote ones pay for the revision `stat`.
            let remote_source = item.entry.location.provider_id.as_str() != "local";
            if remote_source {
                let staged_revision = if item.entry.location.provider_id.as_str() == "archive"
                    && let Some(reader) = &self.archive_reader
                {
                    reader.revision(&item.entry.location, cancellation).await?
                } else {
                    None
                };
                let revision = if let Some((size, modified_at_ms)) = staged_revision {
                    Some(SourceRevision {
                        size: Some(size),
                        modified_at_ms,
                        validator: None,
                    })
                } else {
                    self.source_provider
                        .inspect(&item.entry, cancellation.clone())
                        .await
                        .ok()
                        .map(|summary| SourceRevision {
                            size: summary.size,
                            modified_at_ms: summary.modified_at.map(|at| at.timestamp_millis()),
                            validator: None,
                        })
                };
                if let Some(revision) = revision {
                    progress.note_source_revision(&item.entry.location, revision);
                }
            }
            if !in_place {
                progress.note_partial(&item.entry.location, &temporary, final_destination);
            }
        }
        // Task 0108: the planner picked the strategy from both sides'
        // capabilities and endpoints; execution never re-derives it.
        // A resume appends to the destination by streaming, whatever the endpoints could do.
        let control = std::sync::Arc::new(fm_vfs::CopyControl::default());
        if verify {
            control.request_digest();
        }
        if !carry.alternate_streams {
            control.drop_alternate_streams();
        }
        let (cloned, native_digest) =
            if self.transfer.strategy == TransferStrategy::ServerSideCopy && !in_place {
                self.server_side_copy_with_progress(
                    item,
                    &temporary,
                    progress,
                    pause,
                    cancellation,
                    control.clone(),
                )
                .await?
            } else {
                (false, None)
            };
        pause.checkpoint().await;
        let staged = if !cloned
            && !verify
            && resumed.is_none()
            && item.entry.location.provider_id.as_str() == "archive"
            && temporary.provider_id.as_str() == "local"
            && let Some(reader) = &self.archive_reader
            && let Ok(path) = temporary.to_native_path()
        {
            reader
                .stage_small_local_copy(&item.entry.location, &path, cancellation)
                .await?
        } else {
            None
        };
        // The BLAKE3 digest and length of the bytes read from the source, when this copy streamed
        // or natively copied all of them: verification then reads only the copy (task 0495).
        let mut source_digest: Option<(super::source_digests::FinishedDigests, u64)> =
            native_digest.filter(|_| cloned).map(|digest| {
                (
                    super::source_digests::FinishedDigests {
                        blake3: blake3::Hash::from_bytes(digest.blake3),
                        native: Vec::new(),
                    },
                    digest.bytes,
                )
            });
        // Whether the copy is known to hold all of the source; a native or staged copy does.
        let mut complete = true;
        if let Some(staged) = &staged {
            progress.report_bytes(staged.size);
        } else if !cloned {
            // What the source holds as the transfer starts, to tell a stream that ended early
            // from the end of the file (task 0493).
            let size_before = self.source_size(item, cancellation).await;
            let (mut reader, mut writer) = match &resumed {
                Some(resumed) => {
                    self.open_resumed_streams(item, resumed, progress, pause, cancellation)
                        .await?
                }
                None => {
                    // `file_size` is only ever attempted when the destination
                    // actually benefits from a declared size - its
                    // `TransferCapabilities` advertised `sized_upload`
                    // (Microsoft Graph's resumable upload sessions are the only
                    // such case in this workspace today). Every other destination
                    // (local, SFTP, FTP, S3, WebDAV) never pays for, and can never
                    // fail because of, a size lookup it has no use for.
                    //
                    // `item.bytes` is only a *plan-time* snapshot that can go stale
                    // between planning and this specific item's execution (a batch
                    // operation plans everything up front, then executes items one
                    // at a time), so when a size is actually needed it is re-read
                    // immediately before opening the reader, as close to the
                    // actual transfer as possible (task 0110 review). A failure
                    // here - the source vanished, or it simply does not support
                    // `file_size` - is not fatal: this specific transfer just falls
                    // back to the unknown-size `open_write` path rather than
                    // guessing or refusing outright; if the source has genuinely
                    // vanished, `open_read` right below reports that instead.
                    let expected_size = if self.transfer.destination_sized_upload {
                        self.source_provider
                            .file_size(&item.entry, cancellation.clone())
                            .await
                            .ok()
                    } else {
                        None
                    };
                    // A destination that takes the size also takes the time with the upload, where
                    // its protocol has a way to (task 0508).
                    let options = WriteOptions {
                        overwrite: false,
                        modified_unix_seconds: if expected_size.is_some() {
                            self.source_provider
                                .inspect(&item.entry, cancellation.clone())
                                .await
                                .ok()
                                .and_then(|summary| summary.modified_at)
                                .map(|modified| modified.timestamp())
                        } else {
                            None
                        },
                    };
                    // Direct source -> destination streaming. Both handles belong to
                    // their own provider, so `SFTP -> FTP` (and the reverse) never
                    // stages bytes in a local temporary file: the reader pulls from
                    // one server while the writer pushes to the other.
                    let reader = self.open_copy_source(&item.entry, cancellation).await?;
                    // Routing a known size through `open_write_sized` (task 0110)
                    // rather than the unknown-size `open_write` lets a provider
                    // whose native upload protocol needs the total declared
                    // upfront drive a real bounded-memory, resumable transfer
                    // instead of buffering the whole payload. Every provider that
                    // does not override `open_write_sized` keeps working
                    // unchanged, since its default forwards straight to
                    // `open_write` and ignores the size hint.
                    let writer = match expected_size {
                        Some(expected_size) => {
                            self.destination_provider
                                .open_write_sized(
                                    &temporary,
                                    options,
                                    expected_size,
                                    cancellation.clone(),
                                )
                                .await?
                        }
                        None => {
                            self.destination_provider
                                .open_write(
                                    &temporary,
                                    WriteOptions::default(),
                                    cancellation.clone(),
                                )
                                .await?
                        }
                    };
                    (reader, writer)
                }
            };
            let mut hasher = (verify && resumed.is_none()).then(|| {
                super::source_digests::SourceDigests::new(
                    self.destination_provider.native_hash_algorithms(),
                )
            });
            let transferred = super::stream_pipeline::pump(
                &mut reader,
                &mut writer,
                self.transfer.tuning,
                pause,
                cancellation,
                progress,
                hasher.as_mut(),
            )
            .await;
            // A successful transfer drains and closes the writer before
            // publication. On cancellation or another transfer error, drop
            // it instead: graceful shutdown waits for buffered remote writes
            // and can keep a cancelled operation alive until the entire
            // payload has reached the server.
            drop(reader);
            let transferred = match transferred {
                Ok(bytes) => self
                    .check_complete(item, size_before, resumed_offset + bytes, cancellation)
                    .await
                    .map(|checked| {
                        complete = checked;
                        bytes
                    }),
                Err(error) => Err(error),
            };
            if let Err(error) = transferred {
                drop(writer);
                return Err(error);
            }
            let shutdown = writer.shutdown().await;
            drop(writer);
            shutdown.map_err(copy_stream_error)?;
            if let (Some(hasher), Ok(bytes)) = (hasher, transferred) {
                source_digest = Some((hasher.finish(), bytes));
            }
        }
        pause.checkpoint().await;
        if cancellation.is_cancelled() {
            return Err(fm_vfs::VfsError::Cancelled.into());
        }
        let mut verified_outcome = None;
        if verify {
            // Task 0302: compare the finished private copy with its source BEFORE it can be
            // published, so a mismatching file never appears at the destination.
            let copy = EntryRef {
                id: EntryId::new(),
                location: temporary.clone(),
            };
            // With the digest of the streamed source, only the copy is read back; a mismatch
            // (rare) falls back to the full comparison, which also finds where they differ.
            // A hash the destination already holds settles it without reading the copy back.
            let by_provider_hash = match &source_digest {
                Some((digests, _)) if !digests.native.is_empty() => {
                    self.provider_hash_matches(&temporary, &digests.native, cancellation)
                        .await
                }
                // A copy the server made itself passed nothing through here: when the server can
                // hash both files, neither needs to be downloaded.
                None if cloned => {
                    self.server_hashes_match(&item.entry.location, &temporary, cancellation)
                        .await
                }
                _ => false,
            };
            // `None` when there is no digest of the source to check the copy against.
            let by_digest = match &source_digest {
                _ if by_provider_hash => Some(DigestCheck::Matches),
                Some((digests, bytes)) => Some(
                    check_copy_digest(
                        self.destination_provider.as_ref(),
                        &copy,
                        &digests.blake3,
                        *bytes,
                        pause,
                        cancellation,
                    )
                    .await?,
                ),
                None => None,
            };
            let comparison = match by_digest {
                Some(DigestCheck::Matches) => CopyComparison::Identical,
                Some(DigestCheck::Unreadable) => CopyComparison::Unreadable,
                differs => {
                    let compared = compare_copy(
                        self.source_provider.as_ref(),
                        &item.entry,
                        self.destination_provider.as_ref(),
                        &copy,
                        None,
                        pause,
                        cancellation,
                    )
                    .await?;
                    // A copy already known to differ stays a mismatch when it cannot be compared.
                    match (differs, compared) {
                        (Some(DigestCheck::Differs), CopyComparison::Unreadable) => {
                            CopyComparison::DifferentUnlocated
                        }
                        (_, compared) => compared,
                    }
                }
            };
            match comparison {
                // Counted once the copy is published, so a retry after a failed publish does
                // not count the same file twice.
                CopyComparison::Identical => {
                    verified_outcome = Some(if by_provider_hash {
                        fm_operations::VerificationOutcome::VerifiedByProviderHash
                    } else {
                        fm_operations::VerificationOutcome::Verified
                    });
                }
                CopyComparison::Unreadable => {
                    verified_outcome = Some(fm_operations::VerificationOutcome::NotVerified);
                }
                difference @ (CopyComparison::Different { .. }
                | CopyComparison::DifferentUnlocated) => {
                    progress.note_verification(fm_operations::VerificationOutcome::Mismatch);
                    let discarded = if in_place {
                        Ok(())
                    } else {
                        self.destination_provider
                            .discard_copy(&temporary, CancellationToken::new())
                            .await
                    };
                    self.forget_temporary(&temporary);
                    discarded?;
                    let name = final_destination.name().unwrap_or_default();
                    return Err(ExecutionError::warning(mismatch_warning(
                        item.entry.clone(),
                        &name,
                        difference,
                    )));
                }
            }
        }

        let overwrite = effective == Some(ConflictResolution::Overwrite);
        let mut destination = final_destination.clone();
        let mut suffix = 1_u32;
        let published = if in_place {
            // Appended to the destination itself: nothing to publish.
            EntryRef {
                id: EntryId::new(),
                location: destination.clone(),
            }
        } else {
            loop {
                match self
                    .destination_provider
                    .commit_copy(
                        &item.entry,
                        &temporary,
                        &destination,
                        CopyCommitOptions {
                            overwrite,
                            preserve_metadata: self.commit_carries_metadata(&destination)?,
                        },
                        cancellation.clone(),
                    )
                    .await
                {
                    Ok(published) => break published,
                    Err(fm_vfs::VfsError::AlreadyExists { .. })
                        if effective == Some(ConflictResolution::RenameNew) =>
                    {
                        let name = final_destination
                            .name()
                            .map_err(|error| ExecutionError::Failed(error.to_string()))?;
                        destination = destination_directory
                            .join(&copy_name(&name, suffix))
                            .map_err(|error| ExecutionError::Failed(error.to_string()))?;
                        suffix = suffix.saturating_add(1);
                    }
                    Err(fm_vfs::VfsError::AlreadyExists { .. }) if effective.is_none() => {
                        self.destination_provider
                            .discard_copy(&temporary, CancellationToken::new())
                            .await?;
                        self.forget_temporary(&temporary);
                        let source = self
                            .source_provider
                            .inspect(&item.entry, cancellation.clone())
                            .await?;
                        let destination_summary = self
                            .destination_provider
                            .inspect(
                                &EntryRef {
                                    id: EntryId::new(),
                                    location: destination,
                                },
                                cancellation.clone(),
                            )
                            .await?;
                        if source.kind != destination_summary.kind {
                            return Err(ExecutionError::from(fm_operations::CodedFailure::new(
                                fm_operations::codes::failure::KIND_MISMATCH,
                                "a file and directory cannot replace one another",
                            )));
                        }
                        return Err(conflict_error(&source, &destination_summary));
                    }
                    Err(error) => return Err(error.into()),
                }
            }
        };
        if self.durable {
            // A failure keeps the source: the caller removes it only after success.
            self.destination_provider
                .make_durable(&published.location, cancellation.clone())
                .await?;
        }
        let time_warning =
            if !self.commit_carries_metadata(&published.location)? && keep_modified_times {
                self.keep_modified_time(&item.entry, &published, cancellation)
                    .await
            } else {
                None
            };
        let metadata_warning = if self.transfer.same_endpoint {
            self.carry_metadata(&item.entry, &published, carry, cancellation)
                .await
        } else {
            None
        };
        let evidence = staged.map(|staged| EntryFingerprint {
            entry: published,
            stable_id: true,
            kind: EntryKind::File,
            size: Some(staged.size),
            modified_at: staged.modified_at,
            content_hash: Some(staged.content_hash),
        });
        if in_place {
            self.resumed_destinations
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push((destination, resumed_offset));
        } else {
            // A verified copy was read back already, so reading it again costs nothing new.
            // A clone only: after a byte copy from a slow disk or a share, reading the source
            // again would cost as much as the copy did.
            if control.is_clone() && !verify && item.entry.location.provider_id.as_str() == "local"
            {
                self.copied_from
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .insert(destination.clone(), item.entry.location.clone());
            }
            self.created_destinations
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push((destination, evidence));
        }
        self.forget_temporary(&temporary);
        if let Some(outcome) = verified_outcome {
            progress.note_verification(outcome);
        }
        // A move (`durable`) removes its source only when the copy is known to be whole.
        let unverified =
            !complete || verified_outcome == Some(fm_operations::VerificationOutcome::NotVerified);
        let unverified_warning = (self.durable && unverified)
            .then(|| unverified_warning(&item.entry, final_destination));
        // The copy is published; its date or other metadata may be off.
        let warnings: Vec<_> = time_warning
            .into_iter()
            .chain(metadata_warning)
            .chain(unverified_warning)
            .collect();
        Ok(if warnings.is_empty() {
            ExecutionOutcome::Completed
        } else {
            ExecutionOutcome::CompletedWithWarnings(warnings)
        })
    }
}

/// A private partial a copy proved it can continue from (task 0303), or the existing destination
/// itself when the person chose `Resume` (task 0510).
#[derive(Debug, Clone)]
pub(super) struct ResumedCopy {
    pub(super) partial: Location,
    /// Bytes already in the partial, proven identical to the start of the source.
    pub(super) offset: u64,
}

/// How one file copy resolves conflicts and whether its result is verified (task 0302).
#[derive(Debug, Clone)]
pub(super) struct CopyFileOptions {
    pub(super) effective: Option<ConflictResolution>,
    pub(super) verify: bool,
    /// Give the published copy the source's modification time when the copy crossed providers.
    pub(super) keep_modified_times: bool,
    /// What a copy within one provider carries beyond the usual.
    pub(super) carry: CarryOptions,
    /// The existing destination, proven to be the start of the source, to append to in place.
    pub(super) resume_in_place: Option<ResumedCopy>,
}

/// What this operation's local copies carry. A move deletes its source, so it always keeps the
/// Windows streams; access entries follow only when asked, as moving to another volume does not
/// keep them anywhere else either.
pub(super) fn carry_options(operation: &Operation) -> CarryOptions {
    CarryOptions {
        alternate_streams: operation.keep_windows_metadata
            || operation.kind == fm_operations::OperationKind::Move,
        access_control: operation.keep_windows_metadata,
    }
}

/// Why a copy that differs from its source was not saved.
fn mismatch_warning(
    source: EntryRef,
    name: &str,
    difference: CopyComparison,
) -> fm_operations::OperationEntryError {
    let CopyComparison::Different {
        source_size,
        copy_size,
        offset,
    } = difference
    else {
        return fm_operations::OperationEntryError::new(
            source,
            format!("The copy of {name} did not match its source and was not saved."),
        )
        .with_code(fm_operations::codes::entry_error::VERIFICATION_MISMATCH_UNLOCATED)
        .with_param("name", name);
    };
    fm_operations::OperationEntryError::new(
        source,
        format!(
            "The copy of {name} did not match its source ({source_size} vs {copy_size} bytes, first difference at byte {offset}) and was not saved."
        ),
    )
    .with_code(fm_operations::codes::entry_error::VERIFICATION_MISMATCH)
    .with_param("name", name)
    .with_param("sourceSize", source_size)
    .with_param("copySize", copy_size)
    .with_param("offset", offset)
}

/// A move's copy that is not known to be whole: the source states no size, or the copy could not
/// be read back.
fn unverified_warning(
    source: &EntryRef,
    destination: &Location,
) -> fm_operations::OperationEntryError {
    let name = destination.name().unwrap_or_default();
    fm_operations::OperationEntryError::new(
        source.clone(),
        format!(
            "{name} was copied, but it could not be checked that all of it arrived, so the source was not removed."
        ),
    )
    .with_code(fm_operations::codes::entry_error::SOURCE_KEPT_UNVERIFIED)
    .with_param("name", name)
}

/// One warning naming everything `source`'s copy could not be given, or `None`.
fn metadata_warning(
    source: &EntryRef,
    published: &EntryRef,
    losses: &[MetadataLoss],
) -> Option<fm_operations::OperationEntryError> {
    if losses.is_empty() {
        return None;
    }
    let name = published.location.name().unwrap_or_default();
    let detail = losses
        .iter()
        .map(|loss| format!("{} ({})", loss.item, loss.reason))
        .collect::<Vec<_>>()
        .join(", ");
    Some(
        fm_operations::OperationEntryError::new(
            source.clone(),
            format!("The copy of {name} is complete, but not all metadata was kept: {detail}"),
        )
        .with_code(fm_operations::codes::entry_error::METADATA_NOT_KEPT)
        .with_param("name", name)
        .with_param("detail", detail),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str) -> EntryRef {
        let root = tempfile::tempdir().expect("temp dir");
        EntryRef {
            id: EntryId::new(),
            location: Location::from_native_path(&root.path().join(name)).expect("location"),
        }
    }

    #[test]
    fn every_loss_is_named_in_one_warning() {
        let losses = [
            MetadataLoss {
                item: "creation time".into(),
                reason: "refused".into(),
            },
            MetadataLoss {
                item: "attribute tag".into(),
                reason: "not supported".into(),
            },
        ];
        let warning =
            metadata_warning(&entry("a.txt"), &entry("b.txt"), &losses).expect("a warning");
        assert_eq!(
            warning.message,
            "The copy of b.txt is complete, but not all metadata was kept: \
             creation time (refused), attribute tag (not supported)"
        );
        assert!(metadata_warning(&entry("a"), &entry("b"), &[]).is_none());
    }

    #[test]
    fn a_move_keeps_streams_and_a_copy_only_on_request() {
        use fm_operations::{ConflictPolicy, OperationKind};
        let operation = |kind| Operation::new(kind, Vec::new(), None, ConflictPolicy::Ask);
        let copy = carry_options(&operation(OperationKind::Copy));
        assert_eq!(copy, CarryOptions::default());
        let moved = carry_options(&operation(OperationKind::Move));
        assert!(moved.alternate_streams && !moved.access_control);
        let asked = carry_options(&operation(OperationKind::Copy).with_windows_metadata(true));
        assert!(asked.alternate_streams && asked.access_control);
    }
}
