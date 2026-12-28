//! A new file written through a private temporary beside it, then published without overwriting.
//!
//! Only the temporary is ever removed: an entry under the final name may be someone else's.

use std::sync::Arc;

use fm_domain::{EntryId, Location};
use fm_operations::ExecutionError;
use fm_vfs::{
    CopyCommitOptions, EntryRef, FileSystemProvider, ProviderWriteStream, VfsError, WriteOptions,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

fn entry(location: Location) -> EntryRef {
    EntryRef {
        id: EntryId::new(),
        location,
    }
}

pub(super) struct NewFile {
    provider: Arc<dyn FileSystemProvider>,
    temporary: Location,
    destination: Location,
}

impl NewFile {
    /// Opens the temporary for `name` in `parent`, refusing early when the name is taken.
    pub(super) async fn open(
        provider: &Arc<dyn FileSystemProvider>,
        parent: &Location,
        name: &str,
        cancellation: &CancellationToken,
    ) -> Result<(Self, ProviderWriteStream), ExecutionError> {
        let join = |name: &str| {
            parent
                .join(name)
                .map_err(|error| ExecutionError::Failed(error.to_string()))
        };
        let destination = join(name)?;
        match provider
            .inspect(&entry(destination.clone()), cancellation.clone())
            .await
        {
            Ok(_) => {
                return Err(VfsError::AlreadyExists {
                    location: destination.uri,
                }
                .into());
            }
            Err(VfsError::NotFound { .. }) => {}
            Err(error) => return Err(error.into()),
        }
        let temporary = join(&format!(".fm-new-{}", Uuid::new_v4()))?;
        let writer = provider
            .open_write(&temporary, WriteOptions::default(), cancellation.clone())
            .await?;
        Ok((
            Self {
                provider: Arc::clone(provider),
                temporary,
                destination,
            },
            writer,
        ))
    }

    /// Where the bytes are until [`Self::publish`].
    pub(super) fn temporary(&self) -> &Location {
        &self.temporary
    }

    /// Publishes the written temporary when `written` succeeded, and discards it otherwise. The
    /// writer must have been shut down and dropped.
    pub(super) async fn finish(
        self,
        written: Result<(), ExecutionError>,
        cancellation: &CancellationToken,
    ) -> Result<(), ExecutionError> {
        let published = match written {
            Ok(()) => self
                .provider
                .commit_copy(
                    &entry(self.temporary.clone()),
                    &self.temporary,
                    &self.destination,
                    CopyCommitOptions {
                        overwrite: false,
                        preserve_metadata: false,
                    },
                    cancellation.clone(),
                )
                .await
                .map(drop)
                .map_err(ExecutionError::from),
            Err(error) => Err(error),
        };
        if published.is_err()
            && let Err(error) = self
                .provider
                .discard_copy(&self.temporary, CancellationToken::new())
                .await
        {
            tracing::warn!(%error, "a temporary file could not be removed");
        }
        published
    }
}
