//! Resumable upload staging for the browser host (task 0527).
//!
//! A browser cannot hand the server a path, so each upload is written in chunks to a private
//! staging file under the settings directory. When the last chunk is in, the host starts a
//! *move* operation from staging to the target folder, so conflict rules, progress, pause and
//! cancel are the operation engine's, not this module's. This module only owns the bytes in
//! transit: it never publishes anything into the person's folders itself.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use fm_domain::Location;
use thiserror::Error;
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

/// Largest chunk the host accepts in one `PUT`.
pub(crate) const CHUNK_BYTES: u64 = 8 * 1024 * 1024;
/// Largest file one upload may carry (1 TiB); the disk is the practical limit.
const MAX_UPLOAD_BYTES: u64 = 1 << 40;
/// Uploads open at once, so abandoned sessions cannot fill the table.
const MAX_OPEN_UPLOADS: usize = 64;
/// An upload nothing touched for this long is abandoned and its bytes are deleted.
const IDLE_LIMIT: Duration = Duration::from_secs(24 * 60 * 60);

/// Why an upload call was refused.
#[derive(Debug, Error)]
pub(crate) enum UploadError {
    #[error("the file name is not valid")]
    InvalidName,
    #[error("the file is larger than an upload may be")]
    TooLarge,
    #[error("too many uploads are open")]
    TooManyOpen,
    #[error("there is not enough free space for the upload")]
    NoSpace,
    #[error("no such upload")]
    Unknown,
    /// The chunk does not continue where the server stopped; the client resumes from `received`.
    #[error("the chunk does not continue the upload")]
    OutOfOrder { received: u64 },
    #[error("the chunk is larger than allowed or past the end of the file")]
    BadChunk,
    #[error("the upload is not complete")]
    Incomplete,
    #[error("the upload was already finished")]
    AlreadyFinished,
    #[error("staging failed: {0}")]
    Io(String),
}

struct Session {
    directory: Location,
    name: String,
    size: u64,
    received: u64,
    finished: bool,
    folder: PathBuf,
    /// The move delivering a finished upload, once started.
    delivery: Option<Uuid>,
    touched: Instant,
}

impl Session {
    fn file(&self) -> PathBuf {
        self.folder.join(&self.name)
    }
}

/// What the host needs once the last chunk arrived.
pub(crate) struct FinishedUpload {
    pub(crate) staged_file: PathBuf,
    pub(crate) directory: Location,
}

pub(crate) struct UploadStaging {
    root: PathBuf,
    sessions: tokio::sync::Mutex<HashMap<Uuid, Arc<tokio::sync::Mutex<Session>>>>,
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', '\0'])
}

impl UploadStaging {
    /// Opens the staging area, discarding whatever an earlier run left behind: sessions live in
    /// memory, so nothing from before a restart can be resumed.
    pub(crate) fn new(root: PathBuf) -> Self {
        let _ = std::fs::remove_dir_all(&root);
        Self {
            root,
            sessions: tokio::sync::Mutex::default(),
        }
    }

    /// Starts an upload of `size` bytes named `name` into `directory`.
    pub(crate) async fn create(
        &self,
        directory: Location,
        name: String,
        size: u64,
    ) -> Result<Uuid, UploadError> {
        if !valid_name(&name) {
            return Err(UploadError::InvalidName);
        }
        if size > MAX_UPLOAD_BYTES {
            return Err(UploadError::TooLarge);
        }
        let mut sessions = self.sessions.lock().await;
        if sessions.len() >= MAX_OPEN_UPLOADS {
            return Err(UploadError::TooManyOpen);
        }
        // Everything already announced will still arrive: it counts against the free space.
        let mut announced = size;
        for session in sessions.values() {
            let session = session.lock().await;
            announced = announced.saturating_add(session.size - session.received);
        }
        create_private_directory(&self.root).await?;
        if fs2::available_space(&self.root).is_ok_and(|free| announced > free) {
            return Err(UploadError::NoSpace);
        }
        let id = Uuid::new_v4();
        let folder = self.root.join(id.to_string());
        create_private_directory(&folder).await?;
        let session = Session {
            directory,
            name,
            size,
            received: 0,
            finished: false,
            folder,
            delivery: None,
            touched: Instant::now(),
        };
        let mut options = tokio::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        options
            .open(session.file())
            .await
            .map_err(|error| UploadError::Io(error.to_string()))?;
        sessions.insert(id, Arc::new(tokio::sync::Mutex::new(session)));
        Ok(id)
    }

    async fn session(&self, id: Uuid) -> Result<Arc<tokio::sync::Mutex<Session>>, UploadError> {
        self.sessions
            .lock()
            .await
            .get(&id)
            .cloned()
            .ok_or(UploadError::Unknown)
    }

    /// `(received, size)`: where to resume from.
    pub(crate) async fn status(&self, id: Uuid) -> Result<(u64, u64), UploadError> {
        let session = self.session(id).await?;
        let session = session.lock().await;
        Ok((session.received, session.size))
    }

    /// Appends `bytes` at `start`, which must be exactly what was received so far.
    pub(crate) async fn append(
        &self,
        id: Uuid,
        start: u64,
        bytes: &[u8],
    ) -> Result<u64, UploadError> {
        let session = self.session(id).await?;
        let mut session = session.lock().await;
        if session.finished {
            return Err(UploadError::AlreadyFinished);
        }
        if start != session.received {
            return Err(UploadError::OutOfOrder {
                received: session.received,
            });
        }
        let length = bytes.len() as u64;
        if length == 0 || length > CHUNK_BYTES || session.received + length > session.size {
            return Err(UploadError::BadChunk);
        }
        let mut file = tokio::fs::OpenOptions::new()
            .append(true)
            .open(session.file())
            .await
            .map_err(|error| UploadError::Io(error.to_string()))?;
        // A chunk that fails half way leaves extra bytes; the length on disk is the truth.
        let on_disk = file
            .metadata()
            .await
            .map_err(|error| UploadError::Io(error.to_string()))?
            .len();
        if on_disk != session.received {
            file.set_len(session.received)
                .await
                .map_err(|error| UploadError::Io(error.to_string()))?;
        }
        file.write_all(bytes)
            .await
            .map_err(|error| UploadError::Io(error.to_string()))?;
        file.flush()
            .await
            .map_err(|error| UploadError::Io(error.to_string()))?;
        session.received += length;
        session.touched = Instant::now();
        Ok(session.received)
    }

    /// Marks the upload complete; the caller then moves the staged file into place.
    pub(crate) async fn finish(&self, id: Uuid) -> Result<FinishedUpload, UploadError> {
        let session = self.session(id).await?;
        let mut session = session.lock().await;
        if session.finished {
            return Err(UploadError::AlreadyFinished);
        }
        if session.received != session.size {
            return Err(UploadError::Incomplete);
        }
        session.finished = true;
        session.touched = Instant::now();
        Ok(FinishedUpload {
            staged_file: session.file(),
            directory: session.directory.clone(),
        })
    }

    /// Reopens a finished upload whose delivery could not start, so the client can retry
    /// `finish` instead of losing a fully transferred file.
    pub(crate) async fn reopen(&self, id: Uuid) {
        if let Ok(session) = self.session(id).await {
            session.lock().await.finished = false;
        }
    }

    /// Forgets the upload and deletes its staged bytes.
    pub(crate) async fn abort(&self, id: Uuid) -> Result<(), UploadError> {
        let session = self
            .sessions
            .lock()
            .await
            .remove(&id)
            .ok_or(UploadError::Unknown)?;
        let session = session.lock().await;
        let _ = tokio::fs::remove_dir_all(&session.folder).await;
        Ok(())
    }

    /// Records the operation that delivers a finished upload.
    pub(crate) async fn delivering(&self, id: Uuid, operation: Uuid) {
        if let Ok(session) = self.session(id).await {
            session.lock().await.delivery = Some(operation);
        }
    }

    /// Drops sessions that are over: delivered, given up (`is_over` says so of the delivering
    /// operation: completed with the file skipped, or cancelled) or idle for too long.
    pub(crate) async fn sweep(&self, is_over: impl Fn(Uuid) -> bool) {
        self.sweep_at(Instant::now(), is_over).await;
    }

    async fn sweep_at(&self, now: Instant, is_over: impl Fn(Uuid) -> bool) {
        let mut sessions = self.sessions.lock().await;
        let mut done = Vec::new();
        for (id, session) in sessions.iter() {
            let session = session.lock().await;
            let delivered = session.finished && !session.file().exists();
            let given_up = session.delivery.is_some_and(&is_over);
            // A delivery may wait on a conflict question for as long as the person likes.
            let idle =
                session.delivery.is_none() && now.duration_since(session.touched) >= IDLE_LIMIT;
            if delivered || given_up || idle {
                done.push((*id, session.folder.clone()));
            }
        }
        for (id, folder) in done {
            sessions.remove(&id);
            let _ = tokio::fs::remove_dir_all(folder).await;
        }
    }
}

/// A staging folder only the server's account can read.
async fn create_private_directory(path: &Path) -> Result<(), UploadError> {
    let mut builder = tokio::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    builder.mode(0o700);
    builder
        .create(path)
        .await
        .map_err(|error| UploadError::Io(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> Location {
        // Built from a native path so the URI is valid on every platform.
        Location::from_native_path(&std::env::temp_dir().join("target")).expect("temp path")
    }

    fn staging() -> (tempfile::TempDir, UploadStaging) {
        let directory = tempfile::tempdir().unwrap();
        let staging = UploadStaging::new(directory.path().join("uploads"));
        (directory, staging)
    }

    #[tokio::test]
    async fn an_interrupted_chunk_resumes_from_what_was_received() {
        let (_directory, staging) = staging();
        let id = staging.create(target(), "a.bin".into(), 10).await.unwrap();
        assert_eq!(staging.append(id, 0, b"abcd").await.unwrap(), 4);

        // The second chunk was lost; the client asks where to resume and a chunk that skips
        // ahead is refused with the true offset.
        assert_eq!(staging.status(id).await.unwrap(), (4, 10));
        let error = staging.append(id, 6, b"ghij").await.unwrap_err();
        assert!(matches!(error, UploadError::OutOfOrder { received: 4 }));
        assert_eq!(staging.append(id, 4, b"efghij").await.unwrap(), 10);

        let finished = staging.finish(id).await.unwrap();
        assert_eq!(std::fs::read(finished.staged_file).unwrap(), b"abcdefghij");
    }

    #[tokio::test]
    async fn a_resent_chunk_is_not_appended_twice() {
        let (_directory, staging) = staging();
        let id = staging.create(target(), "a.bin".into(), 8).await.unwrap();
        staging.append(id, 0, b"abcd").await.unwrap();
        assert!(matches!(
            staging.append(id, 0, b"abcd").await,
            Err(UploadError::OutOfOrder { received: 4 })
        ));
    }

    #[tokio::test]
    async fn names_that_climb_or_overrun_are_refused() {
        let (_directory, staging) = staging();
        for name in ["", ".", "..", "../x", "a/b", "a\\b"] {
            assert!(
                matches!(
                    staging.create(target(), name.into(), 1).await,
                    Err(UploadError::InvalidName)
                ),
                "{name:?}"
            );
        }
        let id = staging.create(target(), "ok".into(), 2).await.unwrap();
        assert!(matches!(
            staging.append(id, 0, b"too long").await,
            Err(UploadError::BadChunk)
        ));
    }

    #[tokio::test]
    async fn an_incomplete_upload_cannot_finish_and_abort_deletes_the_bytes() {
        let (directory, staging) = staging();
        let id = staging.create(target(), "a.bin".into(), 4).await.unwrap();
        staging.append(id, 0, b"ab").await.unwrap();
        assert!(matches!(
            staging.finish(id).await,
            Err(UploadError::Incomplete)
        ));
        staging.abort(id).await.unwrap();
        assert!(
            !directory
                .path()
                .join("uploads")
                .join(id.to_string())
                .exists()
        );
        assert!(matches!(
            staging.status(id).await,
            Err(UploadError::Unknown)
        ));
    }

    #[tokio::test]
    async fn a_finished_upload_cannot_be_finished_or_extended_again() {
        let (_directory, staging) = staging();
        let id = staging.create(target(), "a".into(), 1).await.unwrap();
        staging.append(id, 0, b"a").await.unwrap();
        staging.finish(id).await.unwrap();
        assert!(matches!(
            staging.finish(id).await,
            Err(UploadError::AlreadyFinished)
        ));
        assert!(matches!(
            staging.append(id, 1, b"b").await,
            Err(UploadError::AlreadyFinished)
        ));
    }

    #[tokio::test]
    async fn abandoned_and_given_up_uploads_free_their_bytes() {
        let (directory, staging) = staging();
        let idle = staging.create(target(), "idle".into(), 4).await.unwrap();
        let skipped = staging.create(target(), "skipped".into(), 1).await.unwrap();
        staging.append(skipped, 0, b"a").await.unwrap();
        staging.finish(skipped).await.unwrap();
        let operation = Uuid::new_v4();
        staging.delivering(skipped, operation).await;

        // A delivery still waiting on the person keeps its file, however long that takes.
        staging
            .sweep_at(Instant::now() + IDLE_LIMIT, |_| false)
            .await;
        assert!(staging.status(skipped).await.is_ok());
        assert!(staging.status(idle).await.is_err());

        staging.sweep(|id| id == operation).await;
        assert!(staging.status(skipped).await.is_err());
        assert_eq!(
            std::fs::read_dir(directory.path().join("uploads"))
                .unwrap()
                .count(),
            0
        );
    }

    #[tokio::test]
    async fn an_upload_that_cannot_fit_is_refused() {
        let (_directory, staging) = staging();
        assert!(matches!(
            staging
                .create(target(), "huge".into(), MAX_UPLOAD_BYTES)
                .await,
            Err(UploadError::NoSpace)
        ));
    }
}
