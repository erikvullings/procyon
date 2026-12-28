//! The receiving side: files arrive in a staging folder inside the chosen one, are checked, and
//! only then take their place. A broken connection leaves the staging folder, so the same transfer
//! continues where it stopped.

use std::path::{Path, PathBuf};

use sha2::{Digest as _, Sha256};
use tokio::io::{AsyncSeekExt as _, AsyncWriteExt as _};
use uuid::Uuid;

use crate::Progress;
use crate::error::LanError;
use crate::identity::Fingerprint;
use crate::manifest::{Entry, EntryKind, Manifest, STAGING_PREFIX};
use crate::send::{CHUNK, hash_prefix};
use crate::wire::{Channel, Message, SMALL_MESSAGE, unexpected};

const MAX_NUMBERED_NAMES: u32 = 10_000;

/// What happens when a name is taken in the chosen folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConflictPolicy {
    /// The new file gets a number, as in `name (2).txt`.
    #[default]
    KeepBoth,
    /// The new file replaces the old one.
    Replace,
    /// The old file stays.
    Skip,
}

/// How a received transfer ended.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Received {
    /// The files now in the chosen folder.
    pub files: Vec<PathBuf>,
    /// Files left alone because one was there.
    pub skipped: usize,
}

struct Staging {
    folder: PathBuf,
    target: PathBuf,
}

/// Fails when something between the chosen folder and `names` is not a plain folder: a link there
/// would lead outside.
async fn plain_folders(root: &Path, names: &[String]) -> Result<PathBuf, LanError> {
    let mut path = root.to_path_buf();
    for name in names {
        path.push(name);
        match tokio::fs::symlink_metadata(&path).await {
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => return Err(LanError::Manifest(path.display().to_string())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                tokio::fs::create_dir(&path).await?;
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(path)
}

async fn exists(path: &Path) -> bool {
    tokio::fs::symlink_metadata(path).await.is_ok()
}

fn numbered(name: &str, number: u32) -> String {
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => format!("{stem} ({number}).{extension}"),
        _ => format!("{name} ({number})"),
    }
}

/// Puts a finished file in place without overwriting, unless replacing was chosen.
async fn place(
    staged: &Path,
    folder: &Path,
    name: &str,
    policy: ConflictPolicy,
) -> Result<Option<PathBuf>, LanError> {
    let wanted = folder.join(name);
    if policy == ConflictPolicy::Replace {
        let is_folder = tokio::fs::symlink_metadata(&wanted)
            .await
            .is_ok_and(|metadata| metadata.is_dir());
        if !is_folder {
            tokio::fs::rename(staged, &wanted).await?;
            return Ok(Some(wanted));
        }
    }
    for number in 1..MAX_NUMBERED_NAMES {
        let candidate = if number == 1 {
            wanted.clone()
        } else {
            folder.join(numbered(name, number))
        };
        // A hard link fails when the name is taken, so nothing is overwritten even by a race.
        match tokio::fs::hard_link(staged, &candidate).await {
            Ok(()) => {
                tokio::fs::remove_file(staged).await?;
                return Ok(Some(candidate));
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            // Some file systems have no hard links.
            Err(_) if !exists(&candidate).await => {
                tokio::fs::rename(staged, &candidate).await?;
                return Ok(Some(candidate));
            }
            Err(_) => {}
        }
        if policy == ConflictPolicy::Skip {
            tokio::fs::remove_file(staged).await?;
            return Ok(None);
        }
    }
    Err(LanError::Io(std::io::ErrorKind::AlreadyExists.into()))
}

/// Takes the files of an accepted offer into `target`.
pub(crate) async fn transfer(
    channel: &mut Channel,
    peer: Fingerprint,
    transfer: Uuid,
    manifest: &Manifest,
    target: &Path,
    policy: ConflictPolicy,
    progress: &dyn Progress,
) -> Result<Received, LanError> {
    // Named after the sender too, so one device cannot continue another's transfer.
    let staging_name = format!(
        "{STAGING_PREFIX}{}-{}",
        &peer.hex()[..12],
        transfer.simple()
    );
    let staging = Staging {
        folder: plain_folders(target, &[staging_name]).await?,
        target: target.to_path_buf(),
    };
    let mut received = Received::default();
    for entry in &manifest.entries {
        if entry.kind == EntryKind::Folder {
            plain_folders(&staging.target, &entry.path).await?;
        }
    }
    channel.write(&Message::Accepted).await?;
    let mut done = vec![false; manifest.entries.len()];
    loop {
        match channel.read(SMALL_MESSAGE).await? {
            Message::File { index } => {
                let entry = manifest
                    .entries
                    .get(index)
                    .filter(|_| !done.get(index).copied().unwrap_or(true));
                let Some((entry, size)) = entry.and_then(|entry| match entry.kind {
                    EntryKind::File { size } => Some((entry, size)),
                    EntryKind::Folder => None,
                }) else {
                    return Err(LanError::Protocol("asked to write an unlisted file".into()));
                };
                let file = take_file(channel, &staging, index, entry, size, policy, progress);
                if let Some(outcome) = file.await? {
                    done[index] = true;
                    match outcome {
                        Some(path) => received.files.push(path),
                        None => received.skipped += 1,
                    }
                }
            }
            Message::Finished => break,
            other => return Err(unexpected(&other)),
        }
    }
    let _ = tokio::fs::remove_dir_all(&staging.folder).await;
    channel.write(&Message::Completed).await?;
    channel.close().await;
    Ok(received)
}

/// One file. `None` when it arrived damaged and is to be sent again; `Some(None)` when skipped.
async fn take_file(
    channel: &mut Channel,
    staging: &Staging,
    index: usize,
    entry: &Entry,
    size: u64,
    policy: ConflictPolicy,
    progress: &dyn Progress,
) -> Result<Option<Option<PathBuf>>, LanError> {
    let name = entry.display_path();
    let Some((file_name, parents)) = entry.path.split_last() else {
        return Err(LanError::Manifest(name));
    };
    let folder = plain_folders(&staging.target, parents).await?;
    if policy == ConflictPolicy::Skip && exists(&folder.join(file_name)).await {
        channel
            .write(&Message::Resume {
                offset: 0,
                skip: true,
            })
            .await?;
        progress.advanced(&name, size);
        return Ok(Some(None));
    }
    let part = staging.folder.join(format!("{index}.part"));
    let held = match tokio::fs::symlink_metadata(&part).await {
        Ok(metadata) if metadata.is_file() && metadata.len() <= size => metadata.len(),
        Ok(_) => {
            tokio::fs::remove_file(&part).await?;
            0
        }
        Err(_) => 0,
    };
    let mut file = tokio::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&part)
        .await?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; CHUNK];
    hash_prefix(&mut file, held, &mut hasher, &mut buffer).await?;
    file.seek(std::io::SeekFrom::Start(held)).await?;
    channel
        .write(&Message::Resume {
            offset: held,
            skip: false,
        })
        .await?;
    progress.advanced(&name, held);
    let mut left = size - held;
    while left > 0 {
        let wanted = usize::try_from(left).map_or(CHUNK, |left| left.min(CHUNK));
        let read = channel
            .receive
            .read(&mut buffer[..wanted])
            .await?
            .ok_or_else(|| LanError::Connection("the file was cut off".into()))?;
        hasher.update(&buffer[..read]);
        if let Err(error) = file.write_all(&buffer[..read]).await {
            return Err(error.into());
        }
        left -= read as u64;
        progress.advanced(&name, read as u64);
    }
    file.flush().await?;
    file.sync_all().await?;
    drop(file);
    let claimed = match channel.read(SMALL_MESSAGE).await? {
        Message::Checksum { sha256 } => sha256,
        other => return Err(unexpected(&other)),
    };
    let intact = <[u8; 32]>::from(hasher.finalize()) == claimed;
    let outcome = if intact {
        Some(place(&part, &folder, file_name, policy).await?)
    } else {
        tokio::fs::remove_file(&part).await?;
        None
    };
    channel.write(&Message::Stored { intact }).await?;
    Ok(outcome)
}
