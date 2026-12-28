//! The sending side of a transfer.

use std::path::{Path, PathBuf};

use sha2::{Digest as _, Sha256};
use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::Progress;
use crate::error::LanError;
use crate::manifest::{Entry, EntryKind, MAX_ENTRIES, Manifest, STAGING_PREFIX, safe_name};
use crate::wire::{Channel, LARGE_MESSAGE, Message, SMALL_MESSAGE, unexpected};

pub(crate) const CHUNK: usize = 256 * 1024;

/// What was picked to be sent, listed.
#[derive(Debug, Clone)]
pub struct Source {
    pub(crate) manifest: Manifest,
    paths: Vec<PathBuf>,
    /// Symbolic links and other things that are not sent.
    pub skipped: Vec<PathBuf>,
}

impl Source {
    /// Lists the files and folders to send. Symbolic links are not followed.
    ///
    /// # Errors
    /// Something cannot be read, a name cannot be written elsewhere, or there is too much.
    pub fn scan(selection: &[PathBuf]) -> Result<Self, LanError> {
        let mut source = Self {
            manifest: Manifest {
                entries: Vec::new(),
            },
            paths: Vec::new(),
            skipped: Vec::new(),
        };
        for path in selection {
            let name = name_of(path)?;
            source.add(path, vec![name])?;
        }
        source.manifest.validate()?;
        Ok(source)
    }

    /// What will be offered.
    #[must_use]
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    fn add(&mut self, path: &Path, names: Vec<String>) -> Result<(), LanError> {
        if self.manifest.entries.len() >= MAX_ENTRIES {
            return Err(LanError::Manifest("more than 100000 entries".into()));
        }
        let metadata = std::fs::symlink_metadata(path)?;
        let kind = if metadata.is_dir() {
            EntryKind::Folder
        } else if metadata.is_file() {
            EntryKind::File {
                size: metadata.len(),
            }
        } else {
            self.skipped.push(path.to_path_buf());
            return Ok(());
        };
        self.manifest.entries.push(Entry {
            path: names.clone(),
            kind,
        });
        self.paths.push(path.to_path_buf());
        if kind == EntryKind::Folder {
            let mut children = std::fs::read_dir(path)?.collect::<Result<Vec<_>, _>>()?;
            children.sort_by_key(std::fs::DirEntry::file_name);
            for child in children {
                // Half-received files of other transfers are not the person's to send on.
                if child
                    .file_name()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .starts_with(STAGING_PREFIX)
                {
                    self.skipped.push(child.path());
                    continue;
                }
                let mut below = names.clone();
                below.push(name_of(&child.path())?);
                self.add(&child.path(), below)?;
            }
        }
        Ok(())
    }
}

fn name_of(path: &Path) -> Result<String, LanError> {
    path.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| safe_name(name))
        .map(str::to_owned)
        .ok_or_else(|| LanError::Manifest(path.display().to_string()))
}

/// How a transfer ended.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Sent {
    /// Files written on the other device.
    pub files: usize,
    /// Files the other device kept its own version of.
    pub skipped: usize,
}

pub(crate) async fn transfer(
    channel: &mut Channel,
    transfer: Uuid,
    source: &Source,
    progress: &dyn Progress,
) -> Result<Sent, LanError> {
    channel
        .write(&Message::Offer {
            transfer,
            manifest: source.manifest.clone(),
        })
        .await?;
    match channel.expect(SMALL_MESSAGE).await? {
        Message::Accepted => {}
        other => return Err(unexpected(&other)),
    }
    let mut sent = Sent::default();
    for (index, (entry, path)) in source
        .manifest
        .entries
        .iter()
        .zip(&source.paths)
        .enumerate()
    {
        let EntryKind::File { size } = entry.kind else {
            continue;
        };
        // A damaged partial file on the other side is dropped there, so one more try starts anew.
        let mut attempts = 0;
        loop {
            match send_file(channel, index, entry, path, size, progress).await? {
                Outcome::Stored => sent.files += 1,
                Outcome::Skipped => sent.skipped += 1,
                Outcome::Damaged if attempts == 0 => {
                    attempts += 1;
                    continue;
                }
                Outcome::Damaged => return Err(LanError::Corrupt(entry.display_path())),
            }
            break;
        }
    }
    channel.write(&Message::Finished).await?;
    match channel.expect(LARGE_MESSAGE).await? {
        Message::Completed => Ok(sent),
        other => Err(unexpected(&other)),
    }
}

enum Outcome {
    Stored,
    Skipped,
    Damaged,
}

async fn send_file(
    channel: &mut Channel,
    index: usize,
    entry: &Entry,
    path: &Path,
    size: u64,
    progress: &dyn Progress,
) -> Result<Outcome, LanError> {
    let name = entry.display_path();
    channel.write(&Message::File { index }).await?;
    let (offset, skip) = match channel.expect(SMALL_MESSAGE).await? {
        Message::Resume { offset, skip } => (offset, skip),
        other => return Err(unexpected(&other)),
    };
    if skip {
        progress.advanced(&name, size);
        return Ok(Outcome::Skipped);
    }
    if offset > size {
        return Err(LanError::Protocol("asked for more than the file".into()));
    }
    // Still the same file, and not a link put there since the list was made.
    let metadata = tokio::fs::symlink_metadata(path).await?;
    if !metadata.is_file() || metadata.len() != size {
        return Err(LanError::Changed(name));
    }
    let mut file = tokio::fs::File::open(path).await?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; CHUNK];
    hash_prefix(&mut file, offset, &mut hasher, &mut buffer).await?;
    progress.advanced(&name, offset);
    file.seek(std::io::SeekFrom::Start(offset)).await?;
    let mut left = size - offset;
    while left > 0 {
        let wanted = usize::try_from(left).map_or(CHUNK, |left| left.min(CHUNK));
        let read = file.read(&mut buffer[..wanted]).await?;
        if read == 0 {
            return Err(LanError::Changed(name));
        }
        hasher.update(&buffer[..read]);
        channel.send.write_all(&buffer[..read]).await?;
        left -= read as u64;
        progress.advanced(&name, read as u64);
    }
    channel
        .write(&Message::Checksum {
            sha256: hasher.finalize().into(),
        })
        .await?;
    match channel.expect(SMALL_MESSAGE).await? {
        Message::Stored { intact: true } => Ok(Outcome::Stored),
        Message::Stored { intact: false } => Ok(Outcome::Damaged),
        other => Err(unexpected(&other)),
    }
}

pub(crate) async fn hash_prefix(
    file: &mut tokio::fs::File,
    length: u64,
    hasher: &mut Sha256,
    buffer: &mut [u8],
) -> std::io::Result<()> {
    let mut left = length;
    while left > 0 {
        let wanted = usize::try_from(left).map_or(buffer.len(), |left| left.min(buffer.len()));
        let read = file.read(&mut buffer[..wanted]).await?;
        if read == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        hasher.update(&buffer[..read]);
        left -= read as u64;
    }
    Ok(())
}

/// Stops the future when cancelled.
pub(crate) async fn cancellable<T>(
    cancellation: &CancellationToken,
    work: impl Future<Output = Result<T, LanError>>,
) -> Result<T, LanError> {
    tokio::select! {
        biased;
        () = cancellation.cancelled() => Err(LanError::Cancelled),
        result = work => result,
    }
}
