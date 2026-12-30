//! Permanent delete (audited, confirmed) and trash executors.
//!
//! Locks: `DeleteExecutor` counts with the atomics `deleted`/`audited`; `TrashExecutor` owns
//! `restored_entries` (trash locations recorded for undo).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use fm_domain::{EntryKind, Location, ProviderId};
use fm_operations::{
    ConflictResolution, ExecutionError, ExecutionOutcome, Operation, OperationExecutor,
    OperationPlan, OperationProgressReporter, OperationUndo, PauseToken, PlanItem, UndoAction,
    UndoPlan,
};
use fm_platform::PlatformAdapter;
use fm_vfs::{
    EntryRef, FileSystemProvider, ListOptions, ProviderCapabilities, ProviderRegistry,
    RemoveOptions,
};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use super::errors::{copy_stream_error, platform_entry_error};
use super::fingerprint::fingerprint;
use crate::files::folder_size::calculate_directory_size;

pub(super) struct DeleteExecutor {
    pub(super) providers: HashMap<ProviderId, Arc<dyn FileSystemProvider>>,
    pub(super) override_read_only: bool,
    pub(super) audit_log_path: PathBuf,
    pub(super) deleted: AtomicU64,
    pub(super) audited: AtomicBool,
    pub(super) requires_confirmation: bool,
}

pub(super) struct TrashExecutor {
    pub(super) platform: Arc<dyn PlatformAdapter>,
    pub(super) providers: ProviderRegistry,
    pub(super) restored_entries: Mutex<Vec<(Location, Location)>>,
}

impl DeleteExecutor {
    async fn write_audit(&self, operation: &Operation) -> Result<(), ExecutionError> {
        if self.audited.load(Ordering::Acquire) {
            return Ok(());
        }
        if let Some(parent) = self.audit_log_path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(copy_stream_error)?;
        }
        let record = serde_json::json!({
            "timestamp": chrono::Utc::now(),
            "operationId": operation.id.to_string(),
            "kind": "permanentDelete",
            "sources": operation.sources.iter().map(|entry| &entry.location.uri).collect::<Vec<_>>(),
            "deletedItems": self.deleted.load(Ordering::Acquire),
        });
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.audit_log_path)
            .await
            .map_err(copy_stream_error)?;
        file.write_all(format!("{record}\n").as_bytes())
            .await
            .map_err(copy_stream_error)?;
        self.audited.store(true, Ordering::Release);
        Ok(())
    }
}

#[async_trait]
impl OperationExecutor for DeleteExecutor {
    fn requires_confirmation(&self) -> bool {
        self.requires_confirmation
    }
    async fn plan(
        &self,
        operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        let mut items = Vec::new();
        let mut unknown_totals = false;
        for source in &operation.sources {
            let provider = self
                .providers
                .get(&source.location.provider_id)
                .ok_or_else(|| ExecutionError::Failed("delete provider is missing".into()))?;
            let root = provider.inspect(source, cancellation.clone()).await?;
            if source.location.provider_id.as_str() == "local" {
                if root.read_only && !self.override_read_only && !self.requires_confirmation {
                    return Err(ExecutionError::from(
                        fm_operations::CodedFailure::new(
                            fm_operations::codes::failure::READ_ONLY_NEEDS_OVERRIDE,
                            format!(
                                "read-only entry requires explicit override: {}",
                                root.location.uri
                            ),
                        )
                        .with_param("location", &root.location.uri),
                    ));
                }
                items.push(PlanItem::new(
                    EntryRef {
                        id: root.id,
                        location: root.location,
                    },
                    0,
                ));
                unknown_totals = true;
                continue;
            }
            let mut stack = vec![(root, false)];
            while let Some((summary, visited)) = stack.pop() {
                if cancellation.is_cancelled() {
                    return Err(fm_vfs::VfsError::Cancelled.into());
                }
                if summary.read_only && !self.override_read_only && !self.requires_confirmation {
                    return Err(ExecutionError::from(
                        fm_operations::CodedFailure::new(
                            fm_operations::codes::failure::READ_ONLY_NEEDS_OVERRIDE,
                            format!(
                                "read-only entry requires explicit override: {}",
                                summary.location.uri
                            ),
                        )
                        .with_param("location", &summary.location.uri),
                    ));
                }
                let entry = EntryRef {
                    id: summary.id,
                    location: summary.location.clone(),
                };
                if summary.kind == EntryKind::Directory && !visited {
                    stack.push((summary.clone(), true));
                    let mut continuation_token = None;
                    loop {
                        let page = provider
                            .list(
                                &summary.location,
                                ListOptions {
                                    page_size: if summary.location.provider_id.as_str() == "local" {
                                        8192
                                    } else {
                                        512
                                    },
                                    continuation_token,
                                },
                                cancellation.clone(),
                            )
                            .await?;
                        for child in page.entries.into_iter().rev() {
                            stack.push((child, false));
                        }
                        if !page.has_more {
                            break;
                        }
                        continuation_token = page.continuation_token;
                    }
                } else {
                    items.push(PlanItem::new(entry, summary.size.unwrap_or(0)));
                }
            }
        }
        let mut plan = OperationPlan::new(items);
        if unknown_totals {
            plan.total_items = None;
            plan.total_bytes = None;
        }
        Ok(plan)
    }

    async fn execute(
        &self,
        _operation: &Operation,
        item: &PlanItem,
        _resolution: Option<fm_operations::ConflictResolution>,
        progress: &dyn OperationProgressReporter,
        _pause: &PauseToken,
        cancellation: &CancellationToken,
    ) -> Result<fm_operations::ExecutionOutcome, ExecutionError> {
        let provider = self
            .providers
            .get(&item.entry.location.provider_id)
            .ok_or_else(|| ExecutionError::Failed("delete provider is missing".into()))?;
        if item.entry.location.provider_id.as_str() == "local" {
            let removed = Arc::new(AtomicU64::new(0));
            let removal = provider.remove_tree(
                &item.entry,
                self.override_read_only || self.requires_confirmation,
                cancellation.clone(),
                Arc::clone(&removed),
            );
            tokio::pin!(removal);
            let mut ticker = tokio::time::interval(std::time::Duration::from_millis(250));
            let mut published = 0;
            let report = loop {
                tokio::select! {
                    result = &mut removal => break result?,
                    _ = ticker.tick() => {
                        let current = removed.load(Ordering::Relaxed);
                        if current > published {
                            progress.report_items(current - published);
                            published = current;
                        }
                    }
                }
            };
            self.deleted
                .fetch_add(report.removed_items, Ordering::Relaxed);
            if report.removed_items > published {
                progress.report_items(report.removed_items - published);
            }
            if report.cancelled {
                return Err(fm_vfs::VfsError::Cancelled.into());
            }
            return Ok(ExecutionOutcome::BulkCompleted(
                report
                    .failures
                    .into_iter()
                    .map(|failure| match failure.kind {
                        fm_vfs::RemoveFailureKind::ReadOnly => {
                            fm_operations::OperationEntryError::new(
                                failure.entry,
                                format!(
                                    "{}: read-only entry requires explicit override",
                                    failure.path
                                ),
                            )
                            .with_code(fm_operations::codes::entry_error::ENTRY_READ_ONLY)
                            .with_param("path", failure.path)
                        }
                        fm_vfs::RemoveFailureKind::Io(detail) => {
                            fm_operations::OperationEntryError::new(
                                failure.entry,
                                format!("{}: {detail}", failure.path),
                            )
                            .with_code(fm_operations::codes::entry_error::ENTRY_FAILED)
                            .with_param("path", failure.path)
                            .with_param("detail", detail)
                        }
                    })
                    .collect(),
            ));
        }
        match provider
            .remove(
                &item.entry,
                RemoveOptions {
                    recursive: false,
                    use_trash: false,
                },
                cancellation.clone(),
            )
            .await
        {
            Ok(()) => {
                self.deleted.fetch_add(1, Ordering::Relaxed);
                Ok(ExecutionOutcome::Completed)
            }
            Err(error) => Err(ExecutionError::warning(
                fm_operations::OperationEntryError::from_vfs(item.entry.clone(), &error),
            )),
        }
    }

    async fn cleanup_partial(&self, operation: &Operation) -> Result<(), ExecutionError> {
        self.write_audit(operation).await
    }

    async fn finish(
        &self,
        operation: &Operation,
        _cancellation: &CancellationToken,
    ) -> Result<Vec<fm_operations::OperationEntryError>, ExecutionError> {
        self.write_audit(operation).await.map(|()| Vec::new())
    }
}

/// Moves entries to the platform trash (task 0043). Unlike [`DeleteExecutor`],
/// this bypasses [`FileSystemProvider`] entirely: the platform adapter
/// natively relocates the whole entry (file or directory tree) in one call,
/// mirroring how `core.open`/`core.revealInSystemFileManager` dispatch
/// directly to `self.platform` (task 0061). Trash is reversible, so unlike
/// permanent delete there is no mandatory confirmation, read-only override,
/// or audit log.
#[async_trait]
impl OperationExecutor for TrashExecutor {
    async fn plan(
        &self,
        operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        let mut items = Vec::with_capacity(operation.sources.len());
        for source in &operation.sources {
            let provider = self.providers.resolve(&source.location)?;
            provider
                .capabilities_for(&source.location)?
                .require(ProviderCapabilities::LIST)?;
            let summary = provider.inspect(source, cancellation.clone()).await?;
            let bytes = match summary.kind {
                EntryKind::Directory => {
                    calculate_directory_size(
                        provider.as_ref(),
                        summary.location,
                        cancellation.clone(),
                    )
                    .await?
                    .total_bytes
                }
                EntryKind::File | EntryKind::Symlink => summary.size.unwrap_or(0),
            };
            items.push(PlanItem::new(source.clone(), bytes));
        }
        Ok(OperationPlan::new(items))
    }

    async fn execute(
        &self,
        _operation: &Operation,
        item: &PlanItem,
        _resolution: Option<ConflictResolution>,
        _progress: &dyn OperationProgressReporter,
        _pause: &PauseToken,
        _cancellation: &CancellationToken,
    ) -> Result<fm_operations::ExecutionOutcome, ExecutionError> {
        let path = item
            .entry
            .location
            .to_native_path()
            .map_err(|error| ExecutionError::Failed(error.to_string()))?;
        let restore_location =
            self.platform
                .trash_with_restore_location(&path)
                .map_err(|error| {
                    ExecutionError::warning(platform_entry_error(item.entry.clone(), &error))
                })?;
        if let Some(restore_path) = restore_location {
            let restore_location = Location::from_native_path(&restore_path)
                .map_err(|error| ExecutionError::Failed(error.to_string()))?;
            self.restored_entries
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push((item.entry.location.clone(), restore_location));
        }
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
        let restored_entries = self
            .restored_entries
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        if restored_entries.is_empty() {
            return Ok(OperationUndo::unavailable(
                fm_operations::codes::undo::TRASH_NOT_RESTORABLE,
                "The platform did not provide a restorable trash location.",
            ));
        }
        let mut actions = Vec::with_capacity(restored_entries.len());
        for (original, trashed_location) in restored_entries {
            let provider = self.providers.resolve(&trashed_location)?;
            actions.push(UndoAction::RestoreTrash {
                original,
                trashed: fingerprint(&provider, &trashed_location, cancellation).await?,
            });
        }
        Ok(OperationUndo::available(UndoPlan { actions }))
    }
}
