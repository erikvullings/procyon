//! The copy executor: its state, plan, finish and undo evidence.
//!
//! Locks (all owned by `CopyExecutor`, one operation's lifetime): `temporary` (private partials
//! in flight), `planned` (plan items by id), `directories` (directory metadata applied at finish),
//! `claimed` (destination names a parallel copy has taken), `copied_from` (which local source each local copy came from), `root_name`, `completed_root_destination`, `created_destinations` (undo evidence), plus the
//! `space_note` shared with sibling copies of one request. `replaced_existing` is an atomic flag.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use fm_domain::{EntryId, EntryKind, Location};
use fm_operations::{
    ConflictResolution, EntryFingerprint, ExecutionError, ExecutionOutcome, Operation,
    OperationExecutor, OperationPlan, OperationProgressReporter, OperationUndo, PauseToken,
    PlanItem, UndoAction, UndoPlan,
};
use fm_transport_dto::SymlinkPolicyDto;
use fm_vfs::{EntryRef, FileSystemProvider, ListOptions};
use futures::{StreamExt, TryStreamExt, stream};
use tokio_util::sync::CancellationToken;

use super::capacity::verify_capacity;
use super::fingerprint::{fingerprint, fingerprint_of_copy};
use super::transfer_plan::{TransferPlan, TransferStrategy};

/// Larger files are copied one at a time: they keep a disk busy by themselves.
const PARALLEL_LIMIT_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone)]
pub(super) struct PlannedCopyEntry {
    pub(super) kind: EntryKind,
    pub(super) destination: Location,
    pub(super) source: EntryRef,
    pub(super) is_root: bool,
}

pub(super) struct CopyExecutor {
    pub(super) archive_reader: Option<Arc<fm_archive::OperationTarReader>>,
    /// Source file -> the interrupted private partial to try continuing from (task 0303).
    pub(super) resume_hints: Arc<HashMap<Location, Location>>,
    pub(super) source_provider: Arc<dyn FileSystemProvider>,
    pub(super) destination_provider: Arc<dyn FileSystemProvider>,
    pub(super) destination_directory: Location,
    pub(super) temporary: Mutex<HashSet<Location>>,
    pub(super) planned: Mutex<HashMap<String, PlannedCopyEntry>>,
    pub(super) directories: Mutex<Vec<(EntryRef, EntryRef)>>,
    pub(super) symlink_policy: SymlinkPolicyDto,
    pub(super) root_name: Mutex<Option<String>>,
    pub(super) source_override: Option<Location>,
    pub(super) continue_on_error: bool,
    pub(super) completed_root_destination: Mutex<Option<Location>>,
    pub(super) created_destinations: Mutex<Vec<(Location, Option<EntryFingerprint>)>>,
    pub(super) replaced_existing: AtomicBool,
    /// Destinations handed to a parallel copy, case-folded: two names a file system may take
    /// for one are never written at the same time (task 0563).
    pub(super) claimed: Mutex<HashSet<String>>,
    /// Local copies made whole by the local provider, and the file each came from: undo
    /// evidence reads that file instead of the new one (task 0563).
    pub(super) copied_from: Mutex<HashMap<Location, Location>>,
    /// Files a resumed copy appended to in place, with their length before (task 0510): undone by
    /// cutting them back.
    pub(super) resumed_destinations: Mutex<Vec<(Location, u64)>>,
    /// Files `RenameExisting` moved aside: where each was, and the name it was given (task 0510).
    /// Set by a move: each published copy is flushed to disk before its source goes.
    pub(super) durable: bool,
    pub(super) aliases: super::alias::AliasCheck,
    pub(super) renamed_existing: Mutex<Vec<(Location, Location)>>,
    /// Strategy chosen by the planner for this source/destination pair
    /// (task 0108). Decided once, up front, from both sides' capabilities —
    /// execution only obeys it.
    pub(super) transfer: TransferPlan,
    /// Whether `plan` runs the disk-space preflight itself. Group executors turn it off and
    /// check the combined requirement of all their sources instead (task 0272).
    pub(super) check_capacity: bool,
    /// The user chose to proceed although the destination volume looks too small (task 0272).
    pub(super) skip_space_check: bool,
    /// Warning recorded in the operation when `skip_space_check` actually overrode a shortfall;
    /// attached to the first item that completes.
    pub(super) space_note: Arc<Mutex<Option<(u64, u64)>>>,
}

#[async_trait]
impl OperationExecutor for CopyExecutor {
    /// Task 0301: a failed copy item only ever wrote a private `.fm-copy-*` partial, which
    /// `cleanup_partial` discards, and nothing is published until the final rename, so running
    /// the item again after a transient failure is safe.
    fn retry_safe(&self, _operation: &Operation) -> bool {
        true
    }

    async fn plan(
        &self,
        operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        let source = if let Some(location) = &self.source_override {
            EntryRef {
                id: EntryId::new(),
                location: location.clone(),
            }
        } else {
            operation
                .sources
                .first()
                .cloned()
                .ok_or_else(|| ExecutionError::Failed("copy source is missing".into()))?
        };
        let summary = self
            .source_provider
            .inspect(&source, cancellation.clone())
            .await?;
        let root_name = self
            .root_name
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .unwrap_or(summary.name.clone());
        let root_destination = self
            .destination_directory
            .join(&root_name)
            .map_err(|error| ExecutionError::Failed(error.to_string()))?;
        // Descendant/same-entry checks are meaningful only within one provider. Cross-provider
        // copies (including local ↔ archive) have disjoint namespaces by construction.
        if source.location.provider_id == root_destination.provider_id {
            fm_operations::validate_paths(&source.location, &root_destination, cfg!(not(windows)))
                .map_err(|error| ExecutionError::Failed(error.to_string()))?;
        }
        if self.symlink_policy == SymlinkPolicyDto::CopyLink && summary.kind == EntryKind::Directory
        {
            let entry = EntryRef {
                id: summary.id,
                location: summary.location,
            };
            self.planned
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(
                    entry.location.uri.clone(),
                    PlannedCopyEntry {
                        kind: EntryKind::Directory,
                        destination: root_destination.clone(),
                        source: entry.clone(),
                        is_root: true,
                    },
                );
            self.directories
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push((
                    entry.clone(),
                    EntryRef {
                        id: EntryId::new(),
                        location: root_destination,
                    },
                ));
            return Ok(OperationPlan {
                items: vec![PlanItem::new(entry, 0)],
                total_items: None,
                total_bytes: None,
            });
        }
        let root_source_uri = source.location.uri.clone();
        let mut stack = vec![(summary, root_destination)];
        let mut items = Vec::new();
        let mut planned = HashMap::new();
        let mut directories = Vec::new();
        let mut followed_directories = HashSet::new();
        while let Some((summary, destination)) = stack.pop() {
            if cancellation.is_cancelled() {
                return Err(fm_vfs::VfsError::Cancelled.into());
            }
            let plan_entry = EntryRef {
                id: summary.id,
                location: summary.location.clone(),
            };
            let (summary, followed_target) = if summary.kind == EntryKind::Symlink
                && self.symlink_policy == SymlinkPolicyDto::CopyTarget
            {
                let target = self
                    .source_provider
                    .resolve_symlink(&plan_entry, cancellation.clone())
                    .await?;
                if target.kind == EntryKind::Directory && !followed_directories.insert(target.id) {
                    continue;
                }
                (target, true)
            } else {
                (summary, false)
            };
            if summary.kind == EntryKind::Directory
                && !followed_target
                && self.symlink_policy == SymlinkPolicyDto::CopyTarget
            {
                followed_directories.insert(summary.id);
            }
            let source_entry = EntryRef {
                id: summary.id,
                location: summary.location.clone(),
            };
            let bytes = summary.size.unwrap_or(0);
            planned.insert(
                plan_entry.location.uri.clone(),
                PlannedCopyEntry {
                    kind: summary.kind,
                    destination: destination.clone(),
                    source: source_entry.clone(),
                    is_root: plan_entry.location.uri == root_source_uri,
                },
            );
            items.push(PlanItem::new(plan_entry, bytes));
            if summary.kind == EntryKind::Directory {
                directories.push((
                    source_entry,
                    EntryRef {
                        id: EntryId::new(),
                        location: destination.clone(),
                    },
                ));
                let mut continuation_token = None;
                loop {
                    let page = self
                        .source_provider
                        .list(
                            &summary.location,
                            ListOptions {
                                page_size: 512,
                                continuation_token,
                            },
                            cancellation.clone(),
                        )
                        .await?;
                    for child in page.entries.into_iter().rev() {
                        let child_destination = destination
                            .join(&child.name)
                            .map_err(|error| ExecutionError::Failed(error.to_string()))?;
                        stack.push((child, child_destination));
                    }
                    if !page.has_more {
                        break;
                    }
                    continuation_token = page.continuation_token;
                }
            }
        }
        *self.planned.lock().unwrap_or_else(|e| e.into_inner()) = planned;
        *self.directories.lock().unwrap_or_else(|e| e.into_inner()) = directories;
        let plan = OperationPlan::new(items);
        if self.check_capacity {
            verify_capacity(&[self], operation, &plan, cancellation).await?;
        }
        Ok(plan)
    }

    async fn execute(
        &self,
        operation: &Operation,
        item: &PlanItem,
        resolution: Option<ConflictResolution>,
        progress: &dyn OperationProgressReporter,
        pause: &PauseToken,
        cancellation: &CancellationToken,
    ) -> Result<ExecutionOutcome, ExecutionError> {
        let outcome = self
            .execute_item(operation, item, resolution, progress, pause, cancellation)
            .await?;
        Ok(self.with_space_note(item, outcome))
    }

    /// Small local files below the copied roots: most of their time is waiting for the file
    /// system (and a virus scanner), so a few at once finish much sooner (task 0563). Not when
    /// verifying, which counts each result, and not remote files, whose servers limit
    /// connections.
    fn parallel_item(&self, operation: &Operation, item: &PlanItem) -> bool {
        !operation.verify_transfer
            && item.bytes <= PARALLEL_LIMIT_BYTES
            && self.transfer.strategy == TransferStrategy::ServerSideCopy
            && self.destination_directory.provider_id.as_str() == "local"
            && item.entry.location.provider_id.as_str() == "local"
            && self
                .planned
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&item.entry.location.uri)
                .filter(|planned| planned.kind == EntryKind::File && !planned.is_root)
                .and_then(|planned| planned.destination.to_native_path().ok())
                .is_some_and(|path| {
                    self.claimed
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(path.to_string_lossy().to_lowercase())
                })
    }

    async fn expand(
        &self,
        _operation: &Operation,
        item: &PlanItem,
        cancellation: &CancellationToken,
    ) -> Result<Vec<PlanItem>, ExecutionError> {
        if self.symlink_policy != SymlinkPolicyDto::CopyLink {
            return Ok(Vec::new());
        }
        let planned = self
            .planned
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&item.entry.location.uri)
            .cloned();
        let Some(parent) = planned.filter(|planned| planned.kind == EntryKind::Directory) else {
            return Ok(Vec::new());
        };
        let mut items = Vec::new();
        let mut continuation_token = None;
        loop {
            let page = self
                .source_provider
                .list(
                    &parent.source.location,
                    ListOptions {
                        page_size: if parent.source.location.provider_id.as_str() == "local" {
                            8192
                        } else {
                            512
                        },
                        continuation_token,
                    },
                    cancellation.clone(),
                )
                .await?;
            for child in page.entries {
                let destination = parent
                    .destination
                    .join(&child.name)
                    .map_err(|error| ExecutionError::Failed(error.to_string()))?;
                let source = EntryRef {
                    id: child.id,
                    location: child.location,
                };
                self.planned
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(
                        source.location.uri.clone(),
                        PlannedCopyEntry {
                            kind: child.kind,
                            destination: destination.clone(),
                            source: source.clone(),
                            is_root: false,
                        },
                    );
                if child.kind == EntryKind::Directory {
                    self.directories
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push((
                            source.clone(),
                            EntryRef {
                                id: EntryId::new(),
                                location: destination,
                            },
                        ));
                }
                items.push(PlanItem::new(source, child.size.unwrap_or(0)));
            }
            if !page.has_more {
                break;
            }
            continuation_token = page.continuation_token;
        }
        Ok(items)
    }

    async fn cleanup_partial(&self, _operation: &Operation) -> Result<(), ExecutionError> {
        // Called only with no item of this operation in flight.
        let temporary: Vec<Location> = self
            .temporary
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain()
            .collect();
        // Every one is tried: a partial left out here is tracked nowhere else.
        let mut outcome = Ok(());
        for temporary in temporary {
            let discarded = self
                .destination_provider
                .discard_copy(&temporary, CancellationToken::new())
                .await;
            outcome = outcome.and(discarded.map_err(ExecutionError::from));
        }
        outcome
    }

    async fn finish(
        &self,
        operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<Vec<fm_operations::OperationEntryError>, ExecutionError> {
        let mut directories = self
            .directories
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        directories.reverse();
        // Only folders this operation made: one it merged into or skipped keeps its own
        // metadata, as does whatever else holds that name.
        let created: HashSet<Location> = self
            .created_destinations
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|(location, _)| location.clone())
            .collect();
        let mut warnings = Vec::new();
        for (source, destination) in directories {
            if !created.contains(&destination.location) {
                continue;
            }
            if self.commit_carries_metadata(&destination.location)? {
                self.destination_provider
                    .preserve_metadata(&source, &destination, cancellation.clone())
                    .await?;
                warnings.extend(
                    self.carry_metadata(
                        &source,
                        &destination,
                        super::copy_item::carry_options(operation),
                        cancellation,
                    )
                    .await,
                );
            } else if operation.keep_modified_times {
                // After their contents, so writing the files does not move the folder's time.
                // A refusal does not fail the copy, but a move then keeps the folder.
                warnings.extend(
                    self.keep_modified_time(&source, &destination, cancellation)
                        .await,
                );
            }
        }
        Ok(warnings)
    }

    async fn undo_evidence(
        &self,
        _operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationUndo, ExecutionError> {
        if self.replaced_existing.load(Ordering::Acquire) {
            return Ok(OperationUndo::unavailable(
                fm_operations::codes::undo::REPLACED_EXISTING,
                "Undo is unavailable because the copy replaced or merged existing entries.",
            ));
        }
        let mut locations = self
            .created_destinations
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        let renamed = self
            .renamed_existing
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        let mut renamed_actions = Vec::new();
        for (original, moved) in renamed {
            // The new file took the displaced one's name; undo removes it and puts that one back.
            let Some(index) = locations
                .iter()
                .position(|(created, _)| *created == original)
            else {
                return Ok(OperationUndo::unavailable(
                    fm_operations::codes::undo::REPLACED_EXISTING,
                    "Undo is unavailable because the copy replaced or merged existing entries.",
                ));
            };
            let (created, evidence) = locations.remove(index);
            renamed_actions.push(UndoAction::RestoreRenamed {
                created: match evidence {
                    Some(evidence) => evidence,
                    None => fingerprint(&self.destination_provider, &created, cancellation).await?,
                },
                moved: fingerprint(&self.destination_provider, &moved, cancellation).await?,
                original,
            });
        }
        // Independent local reads can overlap without changing the order or strength of undo
        // evidence. Keep remote reads serial to respect provider connection limits.
        let concurrency = if self.destination_directory.provider_id.as_str() == "local" {
            16
        } else {
            1
        };
        let resumed = self
            .resumed_destinations
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        let mut actions = renamed_actions;
        for (location, original_len) in resumed {
            actions.push(UndoAction::TruncateBack {
                current: fingerprint(&self.destination_provider, &location, cancellation).await?,
                original_len,
            });
        }
        let copied_from = self
            .copied_from
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        let copied_from = &copied_from;
        let entries: Vec<_> = stream::iter(locations)
            .map(|(location, evidence)| async move {
                let provider = &self.destination_provider;
                match (evidence, copied_from.get(&location)) {
                    (Some(evidence), _) => Ok(evidence),
                    (None, Some(source)) => {
                        fingerprint_of_copy(provider, &location, source, cancellation).await
                    }
                    (None, None) => fingerprint(provider, &location, cancellation).await,
                }
            })
            .buffered(concurrency)
            .try_collect()
            .await?;
        if !entries.is_empty() {
            actions.push(UndoAction::RemoveCreated { entries });
        }
        Ok(if actions.is_empty() {
            OperationUndo::unavailable(
                fm_operations::codes::undo::NOTHING_TO_UNDO,
                "The copy created no entries to undo.",
            )
        } else {
            OperationUndo::available(UndoPlan { actions })
        })
    }
}

impl CopyExecutor {
    /// Attaches the pending "space check skipped" warning to the first completed item, so the
    /// decision is recorded in the operation's history (task 0272).
    pub(super) fn with_space_note(
        &self,
        item: &PlanItem,
        outcome: ExecutionOutcome,
    ) -> ExecutionOutcome {
        if !matches!(outcome, ExecutionOutcome::Completed) {
            return outcome;
        }
        let note = self
            .space_note
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        match note {
            Some((required, available)) => ExecutionOutcome::CompletedWithWarnings(vec![
                fm_operations::OperationEntryError::new(
                    item.entry.clone(),
                    format!(
                        "Disk-space check skipped at your request: {required} bytes were needed but only \
                         {available} bytes were reported free."
                    ),
                )
                .with_code(fm_operations::codes::entry_error::DISK_SPACE_CHECK_SKIPPED)
                .with_param("required", required)
                .with_param("available", available),
            ]),
            None => outcome,
        }
    }
}
