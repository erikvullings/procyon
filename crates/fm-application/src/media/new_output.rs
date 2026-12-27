//! Writing the result of a file transform as a new entry (geo conversion, image batches):
//! name conflicts are resolved as copy does, the content arrives through a private temporary
//! file, and nothing is replaced unless the person chose that.

use std::sync::{Arc, Mutex, PoisonError};

use fm_domain::{EntryKind, Location};
use fm_operations::{ConflictPolicy, ConflictResolution, ExecutionError};
use fm_vfs::{CopyCommitOptions, EntryRef, FileSystemProvider};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::media::image_metadata_edit::{entry_of, sibling, write_new};
use crate::operations::operation_planner::{conflict_error, copy_name, effective_resolution};

/// What happened to one output.
pub(crate) enum Written {
    /// The person chose to leave the existing file.
    Skipped,
    /// A new entry, which undo may remove.
    Created { location: Location, name: String },
    /// An existing file was replaced, which undo cannot bring back.
    Replaced { name: String },
}

/// Where and how to write one output.
pub(crate) struct NewOutput<'a> {
    pub(crate) source_provider: &'a Arc<dyn FileSystemProvider>,
    pub(crate) source: &'a EntryRef,
    pub(crate) folder_provider: &'a Arc<dyn FileSystemProvider>,
    pub(crate) folder: &'a Location,
    pub(crate) name: &'a str,
    pub(crate) policy: ConflictPolicy,
    pub(crate) resolution: Option<ConflictResolution>,
    /// Holds the temporary file's location while it exists, for `cleanup_partial`.
    pub(crate) temporary: &'a Mutex<Option<Location>>,
}

fn join(folder: &Location, name: &str) -> Result<Location, ExecutionError> {
    folder
        .join(name)
        .map_err(|error| ExecutionError::Failed(error.to_string()))
}

fn slot(temporary: &Mutex<Option<Location>>) -> std::sync::MutexGuard<'_, Option<Location>> {
    temporary.lock().unwrap_or_else(PoisonError::into_inner)
}

impl NewOutput<'_> {
    pub(crate) async fn write(
        self,
        bytes: &[u8],
        cancellation: &CancellationToken,
    ) -> Result<Written, ExecutionError> {
        let mut name = self.name.to_owned();
        let mut destination = join(self.folder, &name)?;
        let mut overwrite = false;
        if let Ok(existing) = self
            .folder_provider
            .inspect(&entry_of(&destination), cancellation.clone())
            .await
        {
            let source = self
                .source_provider
                .inspect(self.source, cancellation.clone())
                .await?;
            match effective_resolution(self.policy, self.resolution) {
                None => return Err(conflict_error(&source, &existing)),
                Some(ConflictResolution::Skip) => return Ok(Written::Skipped),
                Some(ConflictResolution::Overwrite) => {
                    if existing.kind != EntryKind::File {
                        return Err(ExecutionError::from(fm_operations::CodedFailure::new(
                            fm_operations::codes::failure::FOLDER_REPLACE_BLOCKED,
                            "a folder cannot be replaced by a converted file",
                        )));
                    }
                    overwrite = true;
                }
                Some(ConflictResolution::RenameExisting) => {
                    return Err(ExecutionError::Failed(
                        "renaming the existing item is only available for copy and move".into(),
                    ));
                }
                Some(ConflictResolution::Resume) => {
                    return Err(ExecutionError::Failed(
                        "resuming a file is only available for copy".into(),
                    ));
                }
                Some(ConflictResolution::RenameNew) => {
                    (name, destination) = self.free_name(cancellation).await?;
                }
            }
        }

        let temporary = sibling(&destination, &format!(".fm-new-{}.tmp", Uuid::new_v4()))?;
        *slot(self.temporary) = Some(temporary.clone());
        let written = async {
            write_new(self.folder_provider, &temporary, bytes, cancellation).await?;
            self.folder_provider
                .commit_copy(
                    self.source,
                    &temporary,
                    &destination,
                    CopyCommitOptions {
                        overwrite,
                        preserve_metadata: false,
                    },
                    cancellation.clone(),
                )
                .await?;
            Ok::<(), ExecutionError>(())
        }
        .await;
        if written.is_err() {
            let _ = self
                .folder_provider
                .discard_copy(&temporary, CancellationToken::new())
                .await;
        }
        *slot(self.temporary) = None;
        written?;
        Ok(if overwrite {
            Written::Replaced { name }
        } else {
            Written::Created {
                location: destination,
                name,
            }
        })
    }

    async fn free_name(
        &self,
        cancellation: &CancellationToken,
    ) -> Result<(String, Location), ExecutionError> {
        for suffix in 1..=999 {
            let name = copy_name(self.name, suffix);
            let destination = join(self.folder, &name)?;
            if self
                .folder_provider
                .inspect(&entry_of(&destination), cancellation.clone())
                .await
                .is_err()
            {
                return Ok((name, destination));
            }
        }
        Err(ExecutionError::from(fm_operations::CodedFailure::new(
            fm_operations::codes::failure::NAME_COLLISION_LIMIT,
            "too many files with this name already exist",
        )))
    }
}
