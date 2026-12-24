//! Archive creation across providers (task 0498): remote sources are staged into a local
//! temporary folder, and a finished archive (or its volumes) is uploaded to a remote destination.
//!
//! The archive codecs only read and write local files, so this is the seam that lets
//! `createArchive` take sources from, and put the result on, any provider. Staged data lives in a
//! `tempfile::TempDir` that the caller drops when the job ends, however it ends.
//!
//! Owns no locks.

use std::path::{Path, PathBuf};

use fm_domain::{EntryId, EntryKind, Location};
use fm_operations::{ExecutionError, PauseToken};
use fm_vfs::{
    EntryRef, FileSystemProvider, ListOptions, ProviderRegistry, RemoveOptions, VfsError,
    WriteOptions,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

/// Bytes copied between cancellation checks and progress reports. Writes stay at 128 KiB: a
/// single SFTP write of 256 KiB or more never completed against the in-process SSH fixture.
const CHUNK: usize = 128 * 1024;

/// Whether `location` is a plain local path the codecs can read directly.
pub(super) fn is_local(location: &Location) -> bool {
    location.provider_id.as_str() == "local"
}

/// One file or folder found below a remote source.
struct Found {
    /// Path below the staging folder, source name first.
    relative: PathBuf,
    location: Location,
    kind: EntryKind,
    size: u64,
}

async fn list_all(
    provider: &dyn FileSystemProvider,
    location: &Location,
    cancellation: &CancellationToken,
) -> Result<Vec<fm_domain::EntrySummary>, VfsError> {
    let mut entries = Vec::new();
    let mut token = None;
    loop {
        let page = provider
            .list(
                location,
                ListOptions {
                    page_size: 1_000,
                    continuation_token: token.take(),
                },
                cancellation.clone(),
            )
            .await?;
        entries.extend(page.entries);
        match page.continuation_token {
            Some(next) if page.has_more => token = Some(next),
            _ => return Ok(entries),
        }
    }
}

/// Everything below (and including) `source`, folders before their children.
async fn walk(
    provider: &dyn FileSystemProvider,
    source: &Location,
    cancellation: &CancellationToken,
) -> Result<Vec<Found>, ExecutionError> {
    let name = source
        .name()
        .map_err(|error| ExecutionError::Failed(error.to_string()))?;
    let summary = provider
        .inspect(
            &EntryRef {
                id: EntryId::new(),
                location: source.clone(),
            },
            cancellation.clone(),
        )
        .await?;
    let mut found = vec![Found {
        relative: PathBuf::from(&name),
        location: source.clone(),
        kind: summary.kind,
        size: summary.size.unwrap_or(0),
    }];
    if summary.kind != EntryKind::Directory {
        return Ok(found);
    }
    let mut pending = vec![(source.clone(), PathBuf::from(name))];
    while let Some((folder, relative)) = pending.pop() {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled.into());
        }
        for entry in list_all(provider, &folder, cancellation).await? {
            let child = relative.join(&entry.name);
            if entry.kind == EntryKind::Directory {
                pending.push((entry.location.clone(), child.clone()));
            }
            found.push(Found {
                relative: child,
                location: entry.location,
                kind: entry.kind,
                size: entry.size.unwrap_or(0),
            });
        }
    }
    Ok(found)
}

/// The bytes of every file below a remote source.
pub(super) async fn remote_size(
    providers: &ProviderRegistry,
    source: &Location,
    cancellation: &CancellationToken,
) -> Result<u64, ExecutionError> {
    let provider = providers.resolve(source)?;
    Ok(walk(provider.as_ref(), source, cancellation)
        .await?
        .iter()
        .filter(|found| found.kind == EntryKind::File)
        .map(|found| found.size)
        .sum())
}

/// Copies a remote source into `staging/<index>/<name>` and returns that local path. Symlinks are
/// refused, as they are for local sources.
pub(super) async fn stage_source(
    providers: &ProviderRegistry,
    source: &Location,
    index: usize,
    staging: &Path,
    cancellation: &CancellationToken,
    pause: &PauseToken,
    mut on_bytes: impl FnMut(u64),
) -> Result<PathBuf, ExecutionError> {
    let provider = providers.resolve(source)?;
    let root = staging.join(index.to_string());
    for found in walk(provider.as_ref(), source, cancellation).await? {
        let target = root.join(&found.relative);
        match found.kind {
            EntryKind::Directory => std::fs::create_dir_all(&target)
                .map_err(|error| ExecutionError::Failed(error.to_string()))?,
            EntryKind::File => {
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|error| ExecutionError::Failed(error.to_string()))?;
                }
                let mut reader = provider
                    .open_read(
                        &EntryRef {
                            id: EntryId::new(),
                            location: found.location.clone(),
                        },
                        cancellation.clone(),
                    )
                    .await?;
                let mut file = tokio::fs::File::create(&target)
                    .await
                    .map_err(|error| ExecutionError::Failed(error.to_string()))?;
                let mut buffer = vec![0_u8; CHUNK];
                loop {
                    if cancellation.is_cancelled() {
                        return Err(VfsError::Cancelled.into());
                    }
                    if pause.is_paused() {
                        pause.checkpoint().await;
                    }
                    let read = reader
                        .read(&mut buffer)
                        .await
                        .map_err(|error| ExecutionError::Failed(error.to_string()))?;
                    if read == 0 {
                        break;
                    }
                    file.write_all(&buffer[..read])
                        .await
                        .map_err(|error| ExecutionError::Failed(error.to_string()))?;
                    on_bytes(read as u64);
                }
                file.flush()
                    .await
                    .map_err(|error| ExecutionError::Failed(error.to_string()))?;
            }
            EntryKind::Symlink => {
                return Err(ExecutionError::Failed(format!(
                    "{} is a symbolic link; archives do not follow links",
                    found.relative.display()
                )));
            }
        }
    }
    let name = source
        .name()
        .map_err(|error| ExecutionError::Failed(error.to_string()))?;
    Ok(root.join(name))
}

/// Uploads `file` as `destination` on its provider, never replacing an existing entry.
pub(super) async fn upload(
    providers: &ProviderRegistry,
    file: &Path,
    destination: &Location,
    cancellation: &CancellationToken,
    pause: &PauseToken,
) -> Result<(), ExecutionError> {
    let provider = providers.resolve(destination)?;
    let size = std::fs::metadata(file)
        .map_err(|error| ExecutionError::Failed(error.to_string()))?
        .len();
    let mut writer = provider
        .open_write_sized(
            destination,
            WriteOptions {
                overwrite: false,
                ..Default::default()
            },
            size,
            cancellation.clone(),
        )
        .await?;
    let mut reader = tokio::fs::File::open(file)
        .await
        .map_err(|error| ExecutionError::Failed(error.to_string()))?;
    let mut buffer = vec![0_u8; CHUNK];
    loop {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled.into());
        }
        if pause.is_paused() {
            pause.checkpoint().await;
        }
        let read = reader
            .read(&mut buffer)
            .await
            .map_err(|error| ExecutionError::Failed(error.to_string()))?;
        if read == 0 {
            break;
        }
        writer
            .write_all(&buffer[..read])
            .await
            .map_err(|error| ExecutionError::Failed(error.to_string()))?;
    }
    writer
        .shutdown()
        .await
        .map_err(|error| ExecutionError::Failed(error.to_string()))?;
    Ok(())
}

/// Removes a remote source after its archive is safely on the destination (move to archive).
pub(super) async fn remove_remote(
    providers: &ProviderRegistry,
    source: &Location,
    cancellation: &CancellationToken,
) -> Result<(), ExecutionError> {
    let provider = providers.resolve(source)?;
    provider
        .remove(
            &EntryRef {
                id: EntryId::new(),
                location: source.clone(),
            },
            RemoveOptions {
                recursive: true,
                use_trash: false,
            },
            cancellation.clone(),
        )
        .await?;
    Ok(())
}

/// Best effort: deletes uploaded files after a later upload failed, so no half set stays behind.
pub(super) async fn remove_uploaded(providers: &ProviderRegistry, uploaded: &[Location]) {
    for location in uploaded {
        let _ = remove_remote(providers, location, &CancellationToken::new()).await;
    }
}
