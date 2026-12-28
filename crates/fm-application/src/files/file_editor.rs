//! Whole-file editor service (task 0121).
//!
//! Provides load/save through a sibling temporary file and optimistic
//! revision-based conflict detection.

use crate::rejection::{Rejection, reason};
use std::collections::{HashMap, hash_map::DefaultHasher};
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use fm_domain::{EntryId, EntryKind, Location};
use fm_transport_dto::{
    LoadEditableFileRequestDto, LoadEditableFileResponseDto, SaveEditableFileRequestDto,
    SaveEditableFileResponseDto,
};
use fm_vfs::{
    CopyCommitOptions, EntryRef, FileSystemProvider, ProviderCapabilities, ProviderRegistry,
    WriteOptions,
};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Mutex as AsyncMutex;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::error::ApplicationError;
use crate::files::editorconfig;
use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE};
use fm_transport_dto::TextLineEndingDto;
use fm_vfs::detect_text_encoding;

fn encoding_for_label(label: &str) -> Result<&'static Encoding, ApplicationError> {
    Encoding::for_label(label.as_bytes())
        .ok_or_else(|| ApplicationError::InvalidRequest(format!("unknown text encoding `{label}`")))
}

/// The text with every line ending as `\n`, and the dominant convention it had (LF when it had
/// no line ending at all).
fn normalise_line_endings(text: &str) -> (String, TextLineEndingDto) {
    let crlf = text.matches("\r\n").count();
    let lf = text.matches('\n').count() - crlf;
    let cr = text.matches('\r').count() - crlf;
    let dominant = if crlf > lf && crlf >= cr {
        TextLineEndingDto::Crlf
    } else if cr > lf && cr > crlf {
        TextLineEndingDto::Cr
    } else {
        TextLineEndingDto::Lf
    };
    if crlf == 0 && cr == 0 {
        return (text.to_owned(), dominant);
    }
    (text.replace("\r\n", "\n").replace('\r', "\n"), dominant)
}

/// The bytes of `content` in `encoding` (UTF-8 when omitted), with the line ending and byte order
/// mark asked for. A character the encoding cannot hold is an error, never a replacement.
fn encode_text(
    content: &str,
    encoding: Option<&str>,
    line_ending: Option<TextLineEndingDto>,
    byte_order_mark: bool,
) -> Result<Vec<u8>, ApplicationError> {
    let encoding = match encoding {
        Some(label) => encoding_for_label(label)?,
        None => UTF_8,
    };
    let text = match line_ending {
        Some(TextLineEndingDto::Crlf) => std::borrow::Cow::Owned(content.replace('\n', "\r\n")),
        Some(TextLineEndingDto::Cr) => std::borrow::Cow::Owned(content.replace('\n', "\r")),
        Some(TextLineEndingDto::Lf) | None => std::borrow::Cow::Borrowed(content),
    };
    // `encoding_rs` has no UTF-16 encoder (its output encoding is UTF-8), so write the units here.
    if encoding == UTF_16LE || encoding == UTF_16BE {
        let big_endian = encoding == UTF_16BE;
        let unit = |value: u16| {
            if big_endian {
                value.to_be_bytes()
            } else {
                value.to_le_bytes()
            }
        };
        let mut bytes = Vec::with_capacity(text.len() * 2 + 2);
        if byte_order_mark {
            bytes.extend_from_slice(&unit(0xFEFF));
        }
        bytes.extend(text.encode_utf16().flat_map(unit));
        return Ok(bytes);
    }
    let (encoded, _, had_unmappable) = encoding.encode(&text);
    if had_unmappable {
        return Err(ApplicationError::InvalidRequest(format!(
            "the text has characters {} cannot store; save it as UTF-8 instead",
            encoding.name()
        )));
    }
    let mut bytes = Vec::with_capacity(encoded.len() + 3);
    if byte_order_mark && encoding == UTF_8 {
        bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    }
    bytes.extend_from_slice(&encoded);
    Ok(bytes)
}

async fn local_save_target(location: &Location) -> Result<PathBuf, ApplicationError> {
    let path = location
        .to_native_path()
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
    let parent = path
        .parent()
        .ok_or_else(|| {
            ApplicationError::from(Rejection::new(
                reason::CANNOT_EDIT_ROOT,
                "cannot edit a filesystem root",
            ))
        })?
        .to_path_buf();
    let name = path
        .file_name()
        .ok_or_else(|| {
            ApplicationError::from(Rejection::new(
                reason::CANNOT_EDIT_ROOT,
                "cannot edit a filesystem root",
            ))
        })?
        .to_os_string();
    tokio::task::spawn_blocking(move || {
        let canonical_parent = parent.canonicalize().map_err(local_lock_error)?;
        let target = canonical_parent.join(name);
        match target.canonicalize() {
            Ok(path) => Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(target),
            Err(error) => Err(local_lock_error(error)),
        }
    })
    .await
    .map_err(|error| ApplicationError::PlatformOperationFailed(error.to_string()))?
}

fn process_lock_for(target: &Path) -> Arc<AsyncMutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Weak<AsyncMutex<()>>>>> = OnceLock::new();
    let mut locks = LOCKS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if let Some(lock) = locks.get(target).and_then(Weak::upgrade) {
        return lock;
    }
    locks.retain(|_, lock| lock.strong_count() > 0);
    let lock = Arc::new(AsyncMutex::new(()));
    locks.insert(target.to_path_buf(), Arc::downgrade(&lock));
    lock
}

async fn lock_local_save(target: PathBuf) -> Result<std::fs::File, ApplicationError> {
    tokio::task::spawn_blocking(move || {
        let key = Sha256::digest(target.to_string_lossy().as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let cache = fm_settings::data_dirs::cache_dir()
            .ok_or_else(|| {
                ApplicationError::PlatformOperationFailed(
                    "local editor lock cache unavailable".into(),
                )
            })?
            .join("procyon")
            .join("editor-locks");
        std::fs::create_dir_all(&cache).map_err(local_lock_error)?;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(cache.join(format!("{key}.lock")))
            .map_err(local_lock_error)?;
        fs2::FileExt::lock_exclusive(&file).map_err(local_lock_error)?;
        Ok(file)
    })
    .await
    .map_err(|error| ApplicationError::PlatformOperationFailed(error.to_string()))?
}

fn local_lock_error(error: std::io::Error) -> ApplicationError {
    ApplicationError::PlatformOperationFailed(format!("local editor lock: {error}"))
}

pub(crate) struct FileEditorService {
    providers: ProviderRegistry,
    audit_log_path: PathBuf,
}

struct TemporaryCopy {
    provider: Arc<dyn FileSystemProvider>,
    location: Location,
    cancellation: CancellationToken,
    pending: bool,
}

impl TemporaryCopy {
    fn new(
        provider: Arc<dyn FileSystemProvider>,
        location: Location,
        cancellation: CancellationToken,
    ) -> Self {
        Self {
            provider,
            location,
            cancellation,
            pending: true,
        }
    }

    async fn discard(&mut self) {
        self.cancellation.cancel();
        match self
            .provider
            .discard_copy(&self.location, CancellationToken::new())
            .await
        {
            Ok(()) => self.pending = false,
            Err(error) => {
                tracing::warn!(%error, uri = %self.location.uri, "could not discard editor temporary file")
            }
        }
    }
}

impl Drop for TemporaryCopy {
    fn drop(&mut self) {
        if !self.pending {
            return;
        }
        self.cancellation.cancel();
        let provider = Arc::clone(&self.provider);
        let location = self.location.clone();
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => {
                runtime.spawn(async move {
                    if let Err(error) = provider
                        .discard_copy(&location, CancellationToken::new())
                        .await
                    {
                        tracing::warn!(%error, uri = %location.uri, "could not discard cancelled editor temporary file");
                    }
                });
            }
            Err(error) => {
                tracing::error!(%error, uri = %location.uri, "no runtime to discard editor temporary file");
            }
        }
    }
}

impl FileEditorService {
    pub(crate) fn new(providers: ProviderRegistry, audit_log_path: PathBuf) -> Self {
        Self {
            providers,
            audit_log_path,
        }
    }

    /// Loads a complete text file only when it fits `limit_bytes`, the editor's budget.
    pub(crate) async fn load(
        &self,
        request: LoadEditableFileRequestDto,
        limit_bytes: u64,
    ) -> Result<LoadEditableFileResponseDto, ApplicationError> {
        let location: Location = request.location.into();
        let provider = self
            .providers
            .resolve(&location)
            .map_err(ApplicationError::from)?;
        let capabilities = provider
            .capabilities_for(&location)
            .map_err(ApplicationError::from)?;
        capabilities
            .require(ProviderCapabilities::READ)
            .map_err(ApplicationError::from)?;
        let entry = EntryRef {
            id: EntryId::new(),
            location,
        };
        let cancellation = CancellationToken::new();
        let summary = provider
            .inspect(&entry, cancellation.clone())
            .await
            .map_err(ApplicationError::from)?;
        if summary.kind != EntryKind::File {
            return Err(ApplicationError::from(Rejection::new(
                reason::NOT_REGULAR_FILE,
                "only regular files can be edited",
            )));
        }
        let size = provider
            .file_size(&entry, cancellation.clone())
            .await
            .map_err(ApplicationError::from)?;
        if size > limit_bytes {
            return Err(ApplicationError::from(
                Rejection::new(
                    reason::EDITOR_FILE_TOO_LARGE,
                    format!(
                        "file is too large for the editor ({size} bytes; limit is {limit_bytes}); \
                         use the large-file viewer or external editor"
                    ),
                )
                .with("sizeBytes", size)
                .with("limitBytes", limit_bytes),
            ));
        }
        let mut reader = provider
            .open_read(&entry, cancellation)
            .await
            .map_err(ApplicationError::from)?;
        let mut bytes = Vec::with_capacity(size as usize);
        reader
            .read_to_end(&mut bytes)
            .await
            .map_err(read_stream_error)?;
        if fm_vfs::looks_like_binary(&bytes) {
            return Err(ApplicationError::from(Rejection::new(
                reason::EDITOR_BINARY_FILE,
                "binary files cannot be edited in-app; use the external editor",
            )));
        }
        let editor_config = editorconfig::load(provider.as_ref(), &entry.location).await;
        let mut declared_mark = None;
        let (encoding, bom_len) = match request.encoding.as_deref() {
            Some(label) => {
                let encoding = encoding_for_label(label)?;
                let bom_len = Encoding::for_bom(&bytes)
                    .filter(|(found, _)| *found == encoding)
                    .map_or(0, |(_, len)| len);
                (encoding, bom_len)
            }
            None => {
                let detected = detect_text_encoding(&bytes, false);
                let declared = editor_config
                    .as_ref()
                    .and_then(|config| config.charset.as_deref())
                    .and_then(|charset| {
                        editorconfig::charset_override(
                            charset,
                            &bytes,
                            detected.encoding,
                            detected.bom_len,
                        )
                    });
                match declared {
                    Some((encoding, mark)) => {
                        declared_mark = Some(mark);
                        (encoding, 0)
                    }
                    None => (detected.encoding, detected.bom_len),
                }
            }
        };
        let decoded = encoding
            .decode_without_bom_handling_and_without_replacement(&bytes[bom_len..])
            .ok_or_else(|| {
                ApplicationError::from(Rejection::new(
                    reason::EDITOR_NOT_UTF8,
                    format!(
                        "the file is not valid {}; pick another encoding or use the external editor",
                        encoding.name()
                    ),
                ))
            })?;
        let (content, line_ending) = normalise_line_endings(&decoded);
        Ok(LoadEditableFileResponseDto {
            content,
            revision: content_revision(&bytes),
            size,
            encoding: encoding.name().to_ascii_lowercase(),
            line_ending,
            byte_order_mark: declared_mark.unwrap_or(bom_len > 0),
            editor_config,
        })
    }

    /// Safely replaces editable content through a sibling temporary file and
    /// optimistic revision check.
    pub(crate) async fn save(
        &self,
        request: SaveEditableFileRequestDto,
        limit_bytes: u64,
    ) -> Result<SaveEditableFileResponseDto, ApplicationError> {
        let location: Location = request.location.into();
        let destination: Option<Location> = request.destination.map(Into::into);
        let provider = self
            .providers
            .resolve(&location)
            .map_err(ApplicationError::from)?;
        let capabilities = provider
            .capabilities_for(&location)
            .map_err(ApplicationError::from)?;
        capabilities
            .require(ProviderCapabilities::READ | ProviderCapabilities::WRITE)
            .map_err(ApplicationError::from)?;
        let local_target = if location.provider_id.as_str() == "local" {
            Some(local_save_target(&location).await?)
        } else {
            None
        };
        let process_lock = local_target.as_deref().map(process_lock_for);
        let _process_guard = if let Some(lock) = &process_lock {
            Some(lock.lock().await)
        } else {
            None
        };
        let _file_guard = if let Some(target) = local_target {
            Some(lock_local_save(target).await?)
        } else {
            None
        };
        let entry = EntryRef {
            id: EntryId::new(),
            location: location.clone(),
        };
        let cancellation = CancellationToken::new();
        let summary = provider
            .inspect(&entry, cancellation.clone())
            .await
            .map_err(ApplicationError::from)?;
        if summary.kind != EntryKind::File {
            return Err(ApplicationError::from(Rejection::new(
                reason::EDITOR_CANNOT_REPLACE,
                "symlinks and non-files cannot be replaced by the editor",
            )));
        }
        let existing_size = provider
            .file_size(&entry, cancellation.clone())
            .await
            .map_err(ApplicationError::from)?;
        if existing_size > limit_bytes {
            return Err(ApplicationError::from(
                Rejection::new(
                    reason::EDITOR_FILE_TOO_LARGE,
                    format!(
                        "file is too large for the editor ({existing_size} bytes; limit is \
                         {limit_bytes})"
                    ),
                )
                .with("sizeBytes", existing_size)
                .with("limitBytes", limit_bytes),
            ));
        }
        let mut reader = provider
            .open_read(&entry, cancellation.clone())
            .await
            .map_err(ApplicationError::from)?;
        let mut existing = Vec::new();
        reader
            .read_to_end(&mut existing)
            .await
            .map_err(read_stream_error)?;
        let actual_revision = content_revision(&existing);
        let conflicted = actual_revision != request.expected_revision;
        if conflicted && !request.overwrite_conflict {
            return Err(ApplicationError::FileRevisionConflict {
                expected_revision: request.expected_revision,
                actual_revision,
            });
        }
        let bytes = encode_text(
            &request.content,
            request.encoding.as_deref(),
            request.line_ending,
            request.byte_order_mark,
        )?;
        if bytes.len() as u64 > limit_bytes {
            return Err(ApplicationError::from(
                Rejection::new(
                    reason::EDITOR_CONTENT_TOO_LARGE,
                    format!("edited content exceeds the {limit_bytes}-byte limit"),
                )
                .with("limitBytes", limit_bytes),
            ));
        }
        let save_location = destination.as_ref().unwrap_or(&location);
        let parent = save_location
            .parent()
            .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?
            .ok_or_else(|| {
                ApplicationError::from(Rejection::new(
                    reason::CANNOT_EDIT_ROOT,
                    "cannot edit a filesystem root",
                ))
            })?;
        let temporary = parent
            .join(&format!(".fm-edit-{}.tmp", Uuid::new_v4()))
            .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
        let mut temporary_copy = TemporaryCopy::new(
            Arc::clone(&provider),
            temporary.clone(),
            cancellation.clone(),
        );
        let mut writer = match provider
            .open_write(
                &temporary,
                WriteOptions {
                    overwrite: false,
                    ..Default::default()
                },
                cancellation.clone(),
            )
            .await
        {
            Ok(writer) => writer,
            Err(error) => {
                if matches!(error, fm_vfs::VfsError::AlreadyExists { .. }) {
                    temporary_copy.pending = false;
                } else {
                    temporary_copy.discard().await;
                }
                return Err(ApplicationError::from(error));
            }
        };
        if let Err(error) = writer.write_all(&bytes).await {
            drop(writer);
            temporary_copy.discard().await;
            return Err(read_stream_error(error));
        }
        if let Err(error) = writer.shutdown().await {
            drop(writer);
            temporary_copy.discard().await;
            return Err(read_stream_error(error));
        }
        drop(writer);
        if let Err(error) = provider
            .commit_copy(
                &entry,
                &temporary,
                save_location,
                CopyCommitOptions {
                    overwrite: destination.is_none(),
                    preserve_metadata: true,
                },
                cancellation,
            )
            .await
        {
            temporary_copy.discard().await;
            return Err(ApplicationError::from(error));
        }
        temporary_copy.pending = false;
        // The commit keeps the old file's metadata, its modification time included.
        touch(&provider, save_location).await;
        if conflicted {
            if let Some(parent) = self.audit_log_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.audit_log_path)
                .and_then(|mut file| {
                    writeln!(
                        file,
                        "explicit editable-file overwrite uri={}",
                        save_location.uri
                    )
                });
        }
        Ok(SaveEditableFileResponseDto {
            revision: content_revision(&bytes),
            size: bytes.len() as u64,
            overwrote_conflict: conflicted,
        })
    }
}

/// Marks a file as just written, after a commit that kept the replaced file's time. Sync and
/// compare go by that time.
pub(crate) async fn touch(provider: &Arc<dyn FileSystemProvider>, location: &Location) {
    let entry = EntryRef {
        id: EntryId::new(),
        location: location.clone(),
    };
    // A provider that cannot set times keeps the time of the upload, which is current too.
    let _ = provider
        .set_modified_time(
            &entry,
            chrono::Utc::now().timestamp(),
            CancellationToken::new(),
        )
        .await;
}

fn content_revision(bytes: &[u8]) -> String {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

pub(crate) fn read_stream_error(error: std::io::Error) -> ApplicationError {
    ApplicationError::from(fm_vfs::VfsError::Io {
        message: error.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: u64 = 1024 * 1024;
    use fm_vfs_local::LocalFileSystemProvider;

    fn editor(root: &tempfile::TempDir) -> FileEditorService {
        let mut providers = ProviderRegistry::new();
        providers.register(std::sync::Arc::new(LocalFileSystemProvider));
        FileEditorService::new(providers, root.path().join("audit.jsonl"))
    }

    fn location_dto_for(path: &std::path::Path) -> fm_transport_dto::LocationDto {
        Location::from_native_path(path)
            .expect("path must convert to a location")
            .into()
    }

    #[tokio::test]
    async fn load_rejects_binary_files() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("binary.bin");
        std::fs::write(&target, [1, 0, 2]).expect("write binary fixture");

        let error = editor(&dir)
            .load(
                LoadEditableFileRequestDto {
                    location: location_dto_for(&target),
                    encoding: None,
                },
                LIMIT,
            )
            .await
            .expect_err("binary file must be rejected");

        assert!(matches!(
            error,
            ApplicationError::InvalidRequest(_) | ApplicationError::Rejected(_)
        ));
    }

    #[tokio::test]
    async fn load_rejects_oversized_files() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("large.txt");
        std::fs::File::create(&target)
            .expect("create large fixture")
            .set_len(LIMIT + 1)
            .expect("size fixture");

        let error = editor(&dir)
            .load(
                LoadEditableFileRequestDto {
                    location: location_dto_for(&target),
                    encoding: None,
                },
                LIMIT,
            )
            .await
            .expect_err("oversized file must be rejected");

        assert!(matches!(
            error,
            ApplicationError::InvalidRequest(_) | ApplicationError::Rejected(_)
        ));
    }

    #[tokio::test]
    async fn load_returns_content_and_revision_for_text_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("note.txt");
        std::fs::write(&target, b"hello world").expect("write fixture");

        let result = editor(&dir)
            .load(
                LoadEditableFileRequestDto {
                    location: location_dto_for(&target),
                    encoding: None,
                },
                LIMIT,
            )
            .await
            .expect("load must succeed");

        assert_eq!(result.content, "hello world");
        assert_eq!(result.size, 11);
        assert!(!result.revision.is_empty());
    }

    #[tokio::test]
    async fn save_detects_revision_conflict() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("note.txt");
        std::fs::write(&target, b"original").expect("write fixture");
        let location = location_dto_for(&target);

        let editor = editor(&dir);
        let loaded = editor
            .load(
                LoadEditableFileRequestDto {
                    location: location.clone(),
                    encoding: None,
                },
                LIMIT,
            )
            .await
            .expect("load must succeed");

        // Simulate external edit.
        std::fs::write(&target, b"external change").expect("external edit");

        let error = editor
            .save(
                SaveEditableFileRequestDto {
                    location,
                    destination: None,
                    content: "editor content".to_owned(),
                    expected_revision: loaded.revision,
                    overwrite_conflict: false,
                    encoding: None,
                    line_ending: None,
                    byte_order_mark: false,
                },
                LIMIT,
            )
            .await
            .expect_err("revision conflict must be detected");

        assert!(
            matches!(error, ApplicationError::FileRevisionConflict { .. }),
            "expected FileRevisionConflict, got {error}"
        );
        // File must be unchanged.
        assert_eq!(
            std::fs::read_to_string(&target).expect("read target"),
            "external change"
        );
    }

    /// Sync and compare go by the modification time, so a save must not keep the old one.
    #[tokio::test]
    async fn save_gives_the_file_a_new_modification_time() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("note.txt");
        std::fs::write(&target, b"one").expect("write fixture");
        let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        std::fs::File::options()
            .write(true)
            .open(&target)
            .and_then(|file| file.set_modified(old))
            .expect("age fixture");
        let location = location_dto_for(&target);
        let editor = editor(&dir);
        let loaded = editor
            .load(
                LoadEditableFileRequestDto {
                    location: location.clone(),
                    encoding: None,
                },
                LIMIT,
            )
            .await
            .expect("load");

        editor
            .save(
                SaveEditableFileRequestDto {
                    location,
                    destination: None,
                    content: "two".to_owned(),
                    expected_revision: loaded.revision,
                    overwrite_conflict: false,
                    encoding: None,
                    line_ending: None,
                    byte_order_mark: false,
                },
                LIMIT,
            )
            .await
            .expect("save");

        let modified = std::fs::metadata(&target)
            .and_then(|metadata| metadata.modified())
            .expect("modification time");
        assert!(modified > old + std::time::Duration::from_secs(60));
    }

    #[tokio::test]
    async fn save_performs_explicit_overwrite_with_audit() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("note.txt");
        std::fs::write(&target, b"one").expect("write fixture");
        let location = location_dto_for(&target);

        let editor = editor(&dir);
        let loaded = editor
            .load(
                LoadEditableFileRequestDto {
                    location: location.clone(),
                    encoding: None,
                },
                LIMIT,
            )
            .await
            .expect("load");

        std::fs::write(&target, b"two").expect("external edit");

        let saved = editor
            .save(
                SaveEditableFileRequestDto {
                    location,
                    destination: None,
                    content: "three".to_owned(),
                    expected_revision: loaded.revision,
                    overwrite_conflict: true,
                    encoding: None,
                    line_ending: None,
                    byte_order_mark: false,
                },
                LIMIT,
            )
            .await
            .expect("explicit overwrite");

        assert!(saved.overwrote_conflict);
        assert_eq!(
            std::fs::read_to_string(&target).expect("read target"),
            "three"
        );
        let audit = std::fs::read_to_string(dir.path().join("audit.jsonl")).expect("audit log");
        assert!(audit.contains("note.txt"));
    }

    #[tokio::test]
    async fn save_as_creates_sibling_without_changing_source() {
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("source.txt");
        let destination = dir.path().join("copy.txt");
        std::fs::write(&source, b"source content").expect("write fixture");
        let location = location_dto_for(&source);

        let editor = editor(&dir);
        let loaded = editor
            .load(
                LoadEditableFileRequestDto {
                    location: location.clone(),
                    encoding: None,
                },
                LIMIT,
            )
            .await
            .expect("load");

        editor
            .save(
                SaveEditableFileRequestDto {
                    location,
                    destination: Some(location_dto_for(&destination)),
                    content: "copy content".to_owned(),
                    expected_revision: loaded.revision,
                    overwrite_conflict: false,
                    encoding: None,
                    line_ending: None,
                    byte_order_mark: false,
                },
                LIMIT,
            )
            .await
            .expect("save as");

        assert_eq!(
            std::fs::read_to_string(&source).expect("source"),
            "source content"
        );
        assert_eq!(
            std::fs::read_to_string(&destination).expect("destination"),
            "copy content"
        );
    }

    #[tokio::test]
    async fn local_save_of_another_file_does_not_wait_on_unrelated_editor_lock() {
        let dir = tempfile::tempdir().expect("temp dir");
        let first = dir.path().join("first.svg");
        let second = dir.path().join("second.svg");
        std::fs::write(&first, "<svg/>").expect("first fixture");
        std::fs::write(&second, "<svg/>").expect("second fixture");
        let first_location = Location::from_native_path(&first).expect("first location");
        let first_target = local_save_target(&first_location)
            .await
            .expect("canonical target");
        let held_lock = process_lock_for(&first_target);
        let _guard = held_lock.lock().await;

        let location = location_dto_for(&second);
        let editor = editor(&dir);
        let loaded = editor
            .load(
                LoadEditableFileRequestDto {
                    location: location.clone(),
                    encoding: None,
                },
                LIMIT,
            )
            .await
            .expect("load second file");
        tokio::time::timeout(
            std::time::Duration::from_secs(2),
            editor.save(
                SaveEditableFileRequestDto {
                    location,
                    destination: None,
                    content: "<svg id=\"second\"/>".into(),
                    expected_revision: loaded.revision,
                    overwrite_conflict: false,
                    encoding: None,
                    line_ending: None,
                    byte_order_mark: false,
                },
                LIMIT,
            ),
        )
        .await
        .expect("unrelated save must not wait")
        .expect("save second file");
        assert_eq!(
            std::fs::read_to_string(&first).expect("first unchanged"),
            "<svg/>"
        );
        assert_eq!(
            std::fs::read_to_string(&second).expect("second updated"),
            "<svg id=\"second\"/>"
        );
    }

    #[tokio::test]
    async fn failed_save_as_discards_temporary_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("source.txt");
        let destination = dir.path().join("existing.txt");
        std::fs::write(&source, b"source").expect("write source");
        std::fs::write(&destination, b"keep").expect("write destination");
        let editor = editor(&dir);
        let location = location_dto_for(&source);
        let loaded = editor
            .load(
                LoadEditableFileRequestDto {
                    location: location.clone(),
                    encoding: None,
                },
                LIMIT,
            )
            .await
            .expect("load");

        editor
            .save(
                SaveEditableFileRequestDto {
                    location,
                    destination: Some(location_dto_for(&destination)),
                    content: "replacement".to_owned(),
                    expected_revision: loaded.revision,
                    overwrite_conflict: false,
                    encoding: None,
                    line_ending: None,
                    byte_order_mark: false,
                },
                LIMIT,
            )
            .await
            .expect_err("save as cannot replace existing destination");

        assert_eq!(
            std::fs::read_to_string(&destination).expect("destination"),
            "keep"
        );
        assert!(
            !dir.path()
                .read_dir()
                .expect("list directory")
                .any(|entry| entry
                    .expect("directory entry")
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".fm-edit-"))
        );
    }

    #[tokio::test]
    async fn dropping_temporary_copy_discards_file_after_cancellation() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join(".fm-edit-test.tmp");
        std::fs::write(&path, b"partial edit").expect("write temporary");
        let provider: Arc<dyn FileSystemProvider> = Arc::new(LocalFileSystemProvider);
        let location = Location::from_native_path(&path).expect("temporary location");
        let cancellation = CancellationToken::new();
        drop(TemporaryCopy::new(provider, location, cancellation.clone()));
        assert!(cancellation.is_cancelled());

        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while path.exists() {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("temporary file must be discarded");
    }

    async fn load_for(
        dir: &tempfile::TempDir,
        path: &std::path::Path,
        encoding: Option<&str>,
    ) -> Result<LoadEditableFileResponseDto, ApplicationError> {
        editor(dir)
            .load(
                LoadEditableFileRequestDto {
                    location: location_dto_for(path),
                    encoding: encoding.map(str::to_owned),
                },
                LIMIT,
            )
            .await
    }

    async fn save_for(
        dir: &tempfile::TempDir,
        path: &std::path::Path,
        loaded: &LoadEditableFileResponseDto,
        content: &str,
        encoding: Option<&str>,
        byte_order_mark: bool,
    ) -> Result<SaveEditableFileResponseDto, ApplicationError> {
        editor(dir)
            .save(
                SaveEditableFileRequestDto {
                    location: location_dto_for(path),
                    destination: None,
                    content: content.to_owned(),
                    encoding: encoding.map(str::to_owned),
                    line_ending: Some(loaded.line_ending),
                    byte_order_mark,
                    expected_revision: loaded.revision.clone(),
                    overwrite_conflict: false,
                },
                LIMIT,
            )
            .await
    }

    #[tokio::test]
    async fn a_utf16_file_with_crlf_keeps_its_encoding_endings_and_mark_through_an_edit() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("log.txt");
        let mut original = vec![0xFF, 0xFE];
        original.extend("one\r\ntwo\r\n".encode_utf16().flat_map(u16::to_le_bytes));
        std::fs::write(&target, &original).expect("write fixture");

        let loaded = load_for(&dir, &target, None).await.expect("load");
        assert_eq!(loaded.content, "one\ntwo\n");
        assert_eq!(loaded.encoding, "utf-16le");
        assert_eq!(loaded.line_ending, TextLineEndingDto::Crlf);
        assert!(loaded.byte_order_mark);

        save_for(
            &dir,
            &target,
            &loaded,
            "one\ntwo\nthree\n",
            Some(&loaded.encoding),
            true,
        )
        .await
        .expect("save");
        let mut expected = vec![0xFF, 0xFE];
        expected.extend(
            "one\r\ntwo\r\nthree\r\n"
                .encode_utf16()
                .flat_map(u16::to_le_bytes),
        );
        assert_eq!(std::fs::read(&target).expect("read back"), expected);
    }

    #[tokio::test]
    async fn a_windows_1252_file_is_edited_in_place_and_can_be_saved_as_utf8() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("legacy.txt");
        let (original, _, _) = encoding_rs::WINDOWS_1252
            .encode("Café crème brûlée, très bien, à la carte, déjà vu, naïve façade\r");
        std::fs::write(&target, &original).expect("write fixture");

        let loaded = load_for(&dir, &target, None).await.expect("load");
        assert_eq!(loaded.encoding, "windows-1252");
        assert_eq!(loaded.line_ending, TextLineEndingDto::Cr);
        let saved = save_for(
            &dir,
            &target,
            &loaded,
            &loaded.content,
            Some("windows-1252"),
            false,
        )
        .await
        .expect("save");
        assert_eq!(
            std::fs::read(&target).expect("read back"),
            original.to_vec()
        );

        let loaded = load_for(&dir, &target, None).await.expect("reload");
        assert_eq!(saved.revision, loaded.revision);
        save_for(
            &dir,
            &target,
            &loaded,
            &loaded.content,
            Some("utf-8"),
            false,
        )
        .await
        .expect("save as UTF-8");
        let text = std::fs::read_to_string(&target).expect("now UTF-8");
        assert!(text.starts_with("Café crème"));
    }

    #[tokio::test]
    async fn text_the_encoding_cannot_hold_is_refused_not_replaced() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("note.txt");
        std::fs::write(&target, b"plain").expect("write fixture");
        let loaded = load_for(&dir, &target, None).await.expect("load");
        let error = save_for(
            &dir,
            &target,
            &loaded,
            "snowman \u{2603}",
            Some("windows-1252"),
            false,
        )
        .await
        .expect_err("a snowman is not Windows-1252");
        assert!(matches!(error, ApplicationError::InvalidRequest(_)));
        assert_eq!(std::fs::read(&target).expect("untouched"), b"plain");
    }

    #[tokio::test]
    async fn a_picked_encoding_overrides_detection() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("sjis.txt");
        let (original, _, _) = encoding_rs::SHIFT_JIS.encode("日本語");
        std::fs::write(&target, &original).expect("write fixture");
        let loaded = load_for(&dir, &target, Some("shift_jis"))
            .await
            .expect("load");
        assert_eq!(loaded.content, "日本語");
        assert_eq!(loaded.encoding, "shift_jis");
    }
}
