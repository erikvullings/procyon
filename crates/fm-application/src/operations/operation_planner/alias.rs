//! Refuses to replace an entry with itself under another spelling: a symlinked folder, a second
//! mount of one share or a second connection to one server (task 0491).

use std::collections::HashMap;
use std::sync::Mutex;

use fm_domain::{EntryId, Location};
use fm_operations::ExecutionError;
use fm_vfs::{EntryRef, FileSystemProvider, RemoveOptions, VfsError};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// Remembers which pairs of folders turned out to be one, so that replacing many files probes
/// each pair once.
#[derive(Debug, Default)]
pub(super) struct AliasCheck {
    folders: Mutex<HashMap<(String, String), bool>>,
}

impl AliasCheck {
    /// Fails when `destination` is the entry `source` itself. Call before anything that replaces
    /// or removes an existing destination.
    pub(super) async fn ensure_distinct(
        &self,
        source_provider: &dyn FileSystemProvider,
        source: &EntryRef,
        destination_provider: &dyn FileSystemProvider,
        destination: &Location,
        cancellation: &CancellationToken,
    ) -> Result<(), ExecutionError> {
        let refused =
            || ExecutionError::Failed("the destination is the same entry as the source".into());
        if source.location.provider_id == destination.provider_id {
            let existing = EntryRef {
                id: EntryId::new(),
                location: destination.clone(),
            };
            let source = source_provider
                .inspect(source, cancellation.clone())
                .await?;
            let existing = destination_provider
                .inspect(&existing, cancellation.clone())
                .await?;
            if source.id == existing.id {
                return Err(refused());
            }
        }
        let failed = |error: fm_domain::LocationError| ExecutionError::Failed(error.to_string());
        // Only an entry of the same name can be the source seen through an aliased folder.
        if source.location.name().map_err(failed)?.to_lowercase()
            != destination.name().map_err(failed)?.to_lowercase()
        {
            return Ok(());
        }
        let (Some(from), Some(to)) = (
            source.location.parent().map_err(failed)?,
            destination.parent().map_err(failed)?,
        ) else {
            return Ok(());
        };
        let key = (from.uri.clone(), to.uri.clone());
        let known = self
            .folders
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&key)
            .copied();
        let aliased = match known {
            Some(aliased) => aliased,
            None => {
                let aliased = probe(
                    source_provider,
                    &from,
                    destination_provider,
                    &to,
                    cancellation,
                )
                .await?;
                self.folders
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .insert(key, aliased);
                aliased
            }
        };
        if aliased { Err(refused()) } else { Ok(()) }
    }
}

/// Creates a uniquely named marker folder in `to` and looks for it in `from`.
async fn probe(
    source_provider: &dyn FileSystemProvider,
    from: &Location,
    destination_provider: &dyn FileSystemProvider,
    to: &Location,
    cancellation: &CancellationToken,
) -> Result<bool, ExecutionError> {
    let name = format!(".fm-probe-{}", Uuid::new_v4());
    let marker = destination_provider
        .create_directory(to, &name, cancellation.clone())
        .await?;
    let seen = EntryRef {
        id: EntryId::new(),
        location: from
            .join(&name)
            .map_err(|error| ExecutionError::Failed(error.to_string()))?,
    };
    let seen = source_provider.inspect(&seen, cancellation.clone()).await;
    // The marker goes whatever the answer was, also when the operation was cancelled.
    let _ = destination_provider
        .remove(
            &marker,
            RemoveOptions {
                recursive: false,
                use_trash: false,
            },
            CancellationToken::new(),
        )
        .await;
    match seen {
        Ok(_) => Ok(true),
        Err(VfsError::NotFound { .. }) => Ok(false),
        Err(error) => Err(error.into()),
    }
}
