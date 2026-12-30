//! Shared wire types for semantic file operations (specification §7, §8).

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::LocationDto;

/// A request to start one backend-owned semantic operation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StartOperationRequestDto {
    /// Semantic operation discriminator. `type` is the stable JSON field name.
    #[serde(rename = "type")]
    pub operation_type: OperationKindDto,
    /// Provider-neutral source locations.
    pub sources: Vec<LocationDto>,
    /// Optional target directory or entry.
    pub destination: Option<LocationDto>,
    /// Per-source destinations for a batch `rename` (task 0072 multi-rename), one entry per
    /// `sources` item in the same order. Empty for every other operation kind and for a
    /// single-entry rename, which keeps using `destination` instead.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub destinations: Vec<LocationDto>,
    /// Conflict behavior selected before execution.
    pub conflict_policy: OperationConflictPolicyDto,
    /// New child name for `createDirectory`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Archive format requested by a `createArchive` or `moveToArchive` operation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_format: Option<ArchiveFormatDto>,
    /// Compression level (0 through 9) requested for archive creation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_compression_level: Option<i64>,
    /// Password, name encryption, volume size and store options for archive creation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_options: Option<ArchiveCreateOptionsDto>,
    /// Whether a multi-component create-directory name may create missing parents.
    #[serde(default)]
    pub create_intermediate_directories: bool,
    /// UTF-8 text written into the new file by a `createFile` operation (task 0264); an empty
    /// file is created when absent. Existing files are never overwritten.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_content: Option<String>,
    /// An `http` or `https` address a `createFile` operation downloads into the new file
    /// (task 0528); `initialContent` is ignored then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_url: Option<String>,
    /// The user chose to proceed although the destination volume reported too little free
    /// space (task 0272). The decision is recorded in the operation as a warning.
    #[serde(default)]
    pub skip_space_check: bool,
    /// The edit applied by an `editImageMetadata` operation (task 0274).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_metadata_edit: Option<crate::ImageMetadataEditDto>,
    /// The photos and fields of a `writeBackPhotoAnnotations` operation (task 0428).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub photo_write_back: Option<crate::PhotoWriteBackOperationDto>,
    /// The change applied by a `cullPhotos` operation (task 0518).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub photo_culling: Option<crate::PhotoCullingChangeDto>,
    /// The change applied by a `changeAttributes` operation (task 0258).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attribute_change: Option<crate::ChangeAttributesDto>,
    /// The options of a `splitFile` operation (task 0257).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split_file: Option<crate::SplitFileDto>,
    /// What a `transformGeo` operation does with each file (tasks 0281, 0282).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geo_transform: Option<crate::GeoTransformDto>,
    /// What a `transformImages` operation does with each picture (task 0536).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_transform: Option<crate::ImageTransformDto>,
    /// The options of an `editPdf` operation (task 0537).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf_edit: Option<crate::PdfEditDto>,
    /// The options of a `compressComics` operation (task 0562).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comic_compression: Option<crate::ComicCompressionDto>,
    /// The changes of an `editAudioTags` operation (task 0538).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_tag_edit: Option<crate::AudioTagEditDto>,
    /// The message of a `gitCommit` operation (task 0526).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_commit: Option<crate::GitCommitDto>,
    /// Policy for symbolic links encountered during recursive copying.
    #[serde(default)]
    pub symlink_policy: SymlinkPolicyDto,
    /// The user explicitly confirmed an irreversible permanent delete.
    #[serde(default)]
    pub permanent_delete_confirmed: bool,
    /// The user explicitly allowed deletion of read-only entries.
    #[serde(default)]
    pub override_read_only: bool,
    /// Link kind and target form for a `createLink` operation (task 0168).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<LinkRequestDto>,
    /// Verify every copied file against its source before it is published (task 0302). Applies
    /// to `copy` and `duplicate`; other kinds ignore it.
    #[serde(default)]
    pub verify_transfer: bool,
    /// Give a copy that crossed providers the source's modification time (task 0494). Absent
    /// means yes; `false` keeps the time the destination assigned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_modified_times: Option<bool>,
    /// Also carry Windows alternate data streams and explicit access control entries on local
    /// copies (task 0494). Absent means no; a move always keeps the streams.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_windows_metadata: Option<bool>,
    /// A batch rename that keeps going when one rename fails instead of rolling the finished
    /// ones back (task 0524). Absent means all or nothing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_partial: bool,
}

/// Filesystem link or shell shortcut requested by `createLink`.
///
/// The three kinds are deliberately distinct: a symbolic link stores target text, an NTFS
/// junction is a directory mount point with an absolute target, and a `.lnk` shortcut is an
/// ordinary file that only the Windows shell interprets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum LinkKindDto {
    /// POSIX or Windows symbolic link.
    SymbolicLink,
    /// Windows NTFS directory junction.
    Junction,
    /// Windows shell `.lnk` shortcut file.
    Shortcut,
}

/// How a symbolic link records its target.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum LinkTargetStyleDto {
    /// Path relative to the directory containing the link.
    #[default]
    Relative,
    /// Absolute native path.
    Absolute,
}

/// Link parameters carried by a `createLink` start request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LinkRequestDto {
    /// Link kind to create.
    pub kind: LinkKindDto,
    /// Target form; only symbolic links honour `relative`.
    #[serde(default)]
    pub target_style: LinkTargetStyleDto,
}

/// A precondition the user should know about before creating a link kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum LinkRequirementDto {
    /// Windows symbolic links need Developer Mode or an elevated process.
    DeveloperModeOrAdministrator,
    /// Junctions can only point at local directories.
    LocalDirectoryTarget,
    /// Shortcuts are only interpreted by the Windows shell, not by other programs.
    ShellOnly,
}

/// One link kind available for a target/destination pair.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LinkKindOptionDto {
    /// Link kind.
    pub kind: LinkKindDto,
    /// Whether a relative target may be requested.
    pub supports_relative: bool,
    /// Preconditions to explain before execution.
    pub requirements: Vec<LinkRequirementDto>,
    /// Default file name for the new link inside the destination.
    pub suggested_name: String,
}

/// Asks which link kinds can point at `target` from inside `destination`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LinkOptionsRequestDto {
    /// Entry the link will point at.
    pub target: LocationDto,
    /// Directory that will contain the new link.
    pub destination: LocationDto,
}

/// Asks which sources of a planned copy or move already exist, by name, in `destination`, so the
/// confirmation can offer a conflict policy before the job starts (task 0062).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TransferConflictsRequestDto {
    /// Entries that would be copied or moved.
    pub sources: Vec<LocationDto>,
    /// Directory that would receive them.
    pub destination: LocationDto,
}

/// Top-level names of a planned transfer that already exist in its destination.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TransferConflictsDto {
    /// Existing names, in source order.
    pub names: Vec<String>,
    /// False when only a leading subset of a very large selection was checked; the job still
    /// detects any remaining conflicts while it runs.
    pub complete: bool,
}

/// Asks which entry a symbolic link ultimately points at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ResolveLinkTargetRequestDto {
    /// The link (or any other entry, which resolves to itself).
    pub location: LocationDto,
}

/// Link kinds supported for a target placed in a destination directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LinkOptionsDto {
    /// Supported kinds, most portable first. Empty when links cannot be created here.
    pub kinds: Vec<LinkKindOptionDto>,
}

/// Controls recursive-copy handling of symbolic links.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum SymlinkPolicyDto {
    #[default]
    CopyLink,
    CopyTarget,
}

/// Initial semantic operation kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum OperationKindDto {
    /// Package selected local entries into a new archive.
    CreateArchive,
    /// Package selected local entries into a new archive and remove the originals on success.
    MoveToArchive,
    CreateDirectory,
    CreateFile,
    /// Create a symbolic link, junction, or shell shortcut (task 0168).
    CreateLink,
    Rename,
    Copy,
    Move,
    Duplicate,
    Trash,
    Delete,
    Undo,
    /// Rewrite the metadata of image files in place (task 0274).
    EditImageMetadata,
    /// Add missing photo annotations to XMP sidecars or files (task 0428).
    WriteBackPhotoAnnotations,
    /// Set ratings, pick flags and colour labels in XMP (task 0518).
    CullPhotos,
    /// Change permissions, ownership or attributes in place (task 0258).
    ChangeAttributes,
    /// Cut a file into numbered parts (task 0257).
    SplitFile,
    /// Join numbered parts back into one file (task 0257).
    CombineFiles,
    /// Convert or minify geographic files into new files (tasks 0281, 0282).
    TransformGeo,
    /// Resize, convert, rotate or strip pictures into new files (task 0536).
    TransformImages,
    /// Merge, split, edit or compress PDFs into new files (task 0537).
    EditPdf,
    /// Rewriting audio tags (task 0538).
    EditAudioTags,
    /// Compress CBR and CBZ comics into new or replaced archives (task 0562).
    CompressComics,
    /// Sending files to a paired device on the local network (task 0453).
    LanSend,
    /// Receiving files a paired device offered (task 0453).
    LanReceive,
    /// Commits what is staged in the working tree of one folder (task 0526).
    GitCommit,
    /// Fast-forward the current git branch from its upstream (task 0331).
    GitPull,
    /// Push the current git branch to its upstream (task 0331).
    GitPush,
    /// Search files.
    Search,
    /// Compare two directory trees (task 0075).
    Compare,
}

/// Supported formats for archive creation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum ArchiveFormatDto {
    Zip,
    SevenZip,
    Tar,
    TarGz,
    TarXz,
    TarZst,
}

/// Options of a `createArchive` or `moveToArchive` operation beyond format and level (task 0498).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveCreateOptionsDto {
    /// Encrypts the archive with AES-256 (ZIP and 7z). Write-only: never echoed, never logged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    /// Also encrypts the file names (7z with a password).
    #[serde(default)]
    pub encrypt_names: bool,
    /// Splits the archive into volumes of this many MiB (`name.ext.001`, `.002`, …).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split_megabytes: Option<u32>,
    /// Stores files that are already compressed (JPEG, MP4, ZIP, …) instead of compressing them.
    #[serde(default)]
    pub store_compressed: bool,
}

impl std::fmt::Debug for ArchiveCreateOptionsDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArchiveCreateOptionsDto")
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("encrypt_names", &self.encrypt_names)
            .field("split_megabytes", &self.split_megabytes)
            .field("store_compressed", &self.store_compressed)
            .finish()
    }
}

/// Conflict policy carried by an operation request and snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum OperationConflictPolicyDto {
    Ask,
    Skip,
    Overwrite,
    RenameNew,
    KeepNewer,
    OverwriteOlder,
    OverwriteIfSizeDiffers,
}

/// Observable operation lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum OperationStateDto {
    Queued,
    Planning,
    Running,
    Paused,
    WaitingForConflictResolution,
    Cancelling,
    Cancelled,
    Completed,
    CompletedWithWarnings,
    Failed,
    /// Recovered after the backend stopped before a terminal transition.
    Interrupted,
}

/// Progress counters for an operation snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OperationProgressDto {
    /// Completed plan items.
    pub completed_items: u64,
    /// Planned item count.
    pub total_items: Option<u64>,
    /// Completed bytes.
    pub completed_bytes: u64,
    /// Planned bytes.
    pub total_bytes: Option<u64>,
    /// Entry currently processed.
    pub current_entry: Option<EntryRefDto>,
    /// Smoothed byte rate.
    pub bytes_per_second: Option<u64>,
}

/// Complete transport snapshot of an operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OperationDto {
    /// Stable operation identifier.
    pub id: Uuid,
    #[serde(rename = "type")]
    /// Semantic operation discriminator.
    pub operation_type: OperationKindDto,
    /// Current lifecycle state.
    pub state: OperationStateDto,
    /// Stable source references.
    pub sources: Vec<EntryRefDto>,
    /// Optional destination.
    pub destination: Option<LocationDto>,
    /// Latest progress.
    pub progress: OperationProgressDto,
    /// Selected conflict policy.
    pub conflict_policy: OperationConflictPolicyDto,
    /// Acceptance timestamp.
    pub created_at: DateTime<Utc>,
    /// Planning start timestamp.
    pub started_at: Option<DateTime<Utc>>,
    /// Terminal timestamp.
    pub completed_at: Option<DateTime<Utc>>,
    /// Entry-scoped failures that did not abort the operation.
    pub errors: Vec<OperationEntryErrorDto>,
    /// Why the operation failed as a whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<OperationFailureDto>,
    /// One-based FIFO position while waiting for a scheduler permit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_position: Option<u64>,
    /// Concise terminal outcome retained with the operation history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_summary: Option<String>,
    /// Stable code for `result_summary`; clients localise it and fall back to the English text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_summary_code: Option<String>,
    /// Interpolation values (item and warning counts) for `result_summary_code`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub result_summary_params: BTreeMap<String, String>,
    /// Whether this completed operation can currently be undone and, if not, why.
    pub undo: OperationUndoDto,
    /// Original operation reversed by this undo job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo_of: Option<Uuid>,
    /// How verification of the copied files went; absent when it was not requested or nothing
    /// has been checked yet (task 0302).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification: Option<OperationVerificationDto>,
    /// The automation rule that started it (task 0533).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
}

/// How one file of a verified transfer was checked (task 0495).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum VerificationMethodDto {
    /// A hash held or computed by the provider equalled the source's.
    ProviderHash,
    /// The copy was read back and matched.
    ReadBack,
    /// The copy could not be checked.
    NotVerified,
}

/// One file of a verification report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VerifiedFileDto {
    /// Location of the source file.
    pub source: LocationDto,
    /// How its copy was checked.
    pub method: VerificationMethodDto,
}

/// Per-outcome counts of the files a transfer verified (task 0302).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OperationVerificationDto {
    /// Files confirmed identical to their source.
    pub verified: u64,
    /// Of `verified`, the files settled by the provider's own hash, without reading back.
    #[serde(default)]
    pub verified_by_provider_hash: u64,
    /// Files that differed and were not published.
    pub mismatched: u64,
    /// Files the providers could not read back.
    pub not_verified: u64,
    /// Entries with no content to compare, such as symbolic links.
    pub skipped: u64,
    /// How each published file was checked; filled once the operation ended.
    #[serde(default)]
    pub files: Vec<VerifiedFileDto>,
    /// Published files that `files` has no room for.
    #[serde(default)]
    pub files_omitted: u64,
}

/// User-facing undo availability for an operation history row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OperationUndoDto {
    /// A safe undo job may currently be submitted.
    pub available: bool,
    /// Explanation when undo is unavailable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Stable code for `reason` when the backend has one; clients fall back to `reason`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason_code: Option<String>,
    /// Undo job already running or completed for this operation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation_id: Option<Uuid>,
}

/// A bounded page of active and historical operation snapshots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OperationPageDto {
    /// Requested zero-based offset.
    pub offset: u64,
    /// Requested page size after server-side clamping.
    pub limit: u16,
    /// Number of active and retained history entries before paging.
    pub total: u64,
    /// Snapshots in descending creation order.
    pub operations: Vec<OperationDto>,
}

/// Why a whole operation failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OperationFailureDto {
    /// Stable code clients map to localised text.
    pub code: String,
    /// Sanitized English error message (fallback when `code` is unknown).
    pub message: String,
    /// Values the localised text interpolates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<Object>)]
    pub details: Option<serde_json::Value>,
}

/// One non-fatal failure associated with a planned entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OperationEntryErrorDto {
    /// Entry that could not be processed.
    pub entry: EntryRefDto,
    /// Sanitized English error message (fallback when `code` is absent or unknown).
    pub message: String,
    /// Stable code clients map to localised text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// Interpolation values (names, sizes, counts) for `code`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
}

/// Stable provider-neutral reference included in operation snapshots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EntryRefDto {
    /// Stable entry identifier assigned by the backend.
    pub id: Uuid,
    /// Provider-neutral entry location.
    pub location: LocationDto,
}

/// Reserved conflict-resolution request for the dialog introduced by task 0045.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ResolveOperationConflictRequestDto {
    /// Decision for this conflict.
    pub resolution: ConflictResolutionDto,
    /// Whether the decision applies to subsequent similar conflicts.
    pub apply_to_all_similar: bool,
}

/// User decision for a pending conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum ConflictResolutionDto {
    Confirm,
    Skip,
    Overwrite,
    RenameNew,
    RenameExisting,
    Resume,
    CancelOperation,
}

/// Asks which companion files (a photo's `.xmp` sidecars) would travel with these sources
/// (`POST /api/v1/operation-companions`), so a confirmation can say "3 photos and 2 sidecars".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OperationCompanionsRequestDto {
    /// The operation about to start.
    pub operation_type: OperationKindDto,
    /// Its sources.
    pub sources: Vec<LocationDto>,
}

/// One companion file found for a source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OperationCompanionDto {
    /// The companion file.
    pub location: LocationDto,
    /// The source it follows.
    pub primary: LocationDto,
}

/// The companions an operation would take along. Empty when the setting "Keep sidecars with
/// their photos" is off or the operation kind has none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OperationCompanionsResponseDto {
    /// Sources that have companion rules (photos).
    pub primary_count: u32,
    /// The companions, each once.
    pub companions: Vec<OperationCompanionDto>,
}
