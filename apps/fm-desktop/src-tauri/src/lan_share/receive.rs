//! Files sent back through a share's page (task 0539). Each arrives in a private staging folder
//! and only a whole one is handed on; the operation engine then moves it into the chosen folder.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use axum::body::Body;
use axum::http::StatusCode;
use futures::StreamExt;
use futures::future::BoxFuture;
use tokio::io::AsyncWriteExt;
use tokio::sync::Semaphore;

/// Files one share takes, and their bytes together.
const MAX_FILES: usize = 1000;
const MAX_BYTES: u64 = 16 * 1024 * 1024 * 1024;
/// Files arriving at one time.
const MAX_UPLOADS: usize = 4;

/// A sender that says nothing for this long has given up.
const IDLE: Duration = Duration::from_secs(60);

/// How the move of a staged file into the chosen folder ended.
pub(super) type Delivery = BoxFuture<'static, Result<(), String>>;

/// Moves a staged file into the chosen folder.
type Deliver = Arc<dyn Fn(&Path) -> Delivery + Send + Sync>;

/// 128 random bits in hexadecimal.
pub(super) fn secret() -> String {
    fm_credentials::random_bytes::<16>()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[derive(Debug, thiserror::Error)]
pub(super) enum ReceiveError {
    #[error("that file name cannot be used")]
    Name,
    #[error("this share does not take more files")]
    Full,
    #[error("there is not enough free space")]
    NoSpace,
    #[error("a file of that name is already there")]
    Skipped,
    #[error("too many files at once; try again shortly")]
    Busy,
    #[error("the file did not arrive whole")]
    Incomplete,
    #[error("the file could not be kept")]
    Io(#[from] std::io::Error),
    #[error("the file could not be delivered: {0}")]
    Delivery(String),
}

impl ReceiveError {
    pub(super) fn status(&self) -> StatusCode {
        match self {
            Self::Name | Self::Incomplete => StatusCode::BAD_REQUEST,
            Self::Full => StatusCode::PAYLOAD_TOO_LARGE,
            Self::NoSpace => StatusCode::INSUFFICIENT_STORAGE,
            Self::Skipped => StatusCode::CONFLICT,
            Self::Busy => StatusCode::SERVICE_UNAVAILABLE,
            Self::Io(_) | Self::Delivery(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

/// What a share that takes files needs.
pub(crate) struct Receiver {
    folder: PathBuf,
    staging: PathBuf,
    deliver: Deliver,
    files: AtomicUsize,
    bytes: AtomicU64,
    uploads: Semaphore,
}

impl Receiver {
    /// Takes files for `folder`, handing each whole one to `deliver`.
    pub(crate) fn new(
        folder: &Path,
        deliver: impl Fn(&Path) -> Delivery + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        if !std::fs::metadata(folder)?.is_dir() {
            return Err(std::io::Error::other(
                "files can only be received into a folder",
            ));
        }
        let staging = std::env::temp_dir().join(format!("procyon-receive-{}", secret()));
        private_folder(&staging)?;
        Ok(Self {
            folder: folder.to_owned(),
            staging,
            deliver: Arc::new(deliver),
            files: AtomicUsize::new(0),
            bytes: AtomicU64::new(0),
            uploads: Semaphore::new(MAX_UPLOADS),
        })
    }

    /// The folder's own name, for the list of shares.
    pub(super) fn folder_name(&self) -> String {
        self.folder.file_name().map_or_else(
            || self.folder.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        )
    }

    /// Stores the file `name`, of `announced` bytes, from `body` and delivers it.
    pub(super) async fn receive(
        &self,
        name: &str,
        announced: u64,
        body: Body,
    ) -> Result<(), ReceiveError> {
        // A hidden file (`.zshenv`, `.ssh`...) can change how this computer behaves, unseen.
        if !fm_lan::safe_name(name) || name.starts_with('.') {
            return Err(ReceiveError::Name);
        }
        let _slot = self.uploads.try_acquire().map_err(|_| ReceiveError::Busy)?;
        if self.files.fetch_add(1, Ordering::Relaxed) >= MAX_FILES {
            return Err(ReceiveError::Full);
        }
        if fs2::available_space(&self.staging).is_ok_and(|free| announced > free) {
            return Err(ReceiveError::NoSpace);
        }
        // A folder of its own, so that two files of one name do not meet.
        let staged = Staged::new(&self.staging)?;
        let path = staged.folder.join(name);
        let mut file = tokio::fs::File::create_new(&path).await?;
        let mut chunks = body.into_data_stream();
        while let Some(chunk) = tokio::time::timeout(IDLE, chunks.next())
            .await
            .map_err(|_| ReceiveError::Incomplete)?
        {
            let chunk = chunk.map_err(|_| ReceiveError::Incomplete)?;
            let size = chunk.len() as u64;
            if self.bytes.fetch_add(size, Ordering::Relaxed) + size > MAX_BYTES {
                return Err(ReceiveError::Full);
            }
            file.write_all(&chunk).await?;
        }
        file.flush().await?;
        drop(file);
        // Answered only once the file is where it belongs: the sender still has it otherwise.
        (self.deliver)(&path)
            .await
            .map_err(ReceiveError::Delivery)?;
        if path.exists() {
            return Err(ReceiveError::Skipped);
        }
        drop(staged);
        Ok(())
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        // Every upload removes its own folder, so this is empty by now.
        let _ = std::fs::remove_dir(&self.staging);
    }
}

/// The folder one upload arrives in, gone with whatever is left in it.
struct Staged {
    folder: PathBuf,
}

impl Staged {
    fn new(staging: &Path) -> std::io::Result<Self> {
        let folder = staging.join(secret());
        private_folder(&folder)?;
        Ok(Self { folder })
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// A new folder only this user can look into.
fn private_folder(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(path)
    }
    // Windows: the folder inherits who may read it from the temporary folder.
    #[cfg(not(unix))]
    std::fs::create_dir(path)
}

/// The part of the page that sends files back.
pub(super) fn form(nonce: &str) -> String {
    format!(
        "<h2>Send files</h2><input type=\"file\" id=\"files\" multiple><ul id=\"sent\"></ul>\
         <script nonce=\"{nonce}\">\
         const input=document.getElementById('files'),list=document.getElementById('sent');\
         input.onchange=async()=>{{for(const file of input.files){{\
         const row=list.appendChild(document.createElement('li'));\
         row.textContent=file.name+' \\u2026';\
         let done=false;\
         try{{done=(await fetch('upload/'+encodeURIComponent(file.name),{{method:'PUT',body:file}})).ok}}catch(e){{}}\
         row.textContent=file.name+(done?' \\u2713':' \\u2717')}}input.value=''}}\
         </script>"
    )
}
