use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use fm_domain::{EntryKind, Location, OperationId};
use fm_vfs::{AttributeChange, EntryRef};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Why a whole operation failed; kept so the reason survives the live event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OperationFailure {
    /// Stable machine-readable code clients map to localised text.
    pub code: String,
    /// Sanitized English fallback.
    pub message: String,
    /// Values the localised text interpolates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Value>,
}

/// A backend-owned mutating filesystem job (specification §17).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Operation {
    /// Stable job identifier.
    pub id: OperationId,
    /// Semantic mutation requested by the caller.
    pub kind: OperationKind,
    /// Current lifecycle state.
    pub state: OperationState,
    /// Entries affected by the mutation.
    pub sources: Vec<EntryRef>,
    /// Destination, when the operation has one.
    pub destination: Option<Location>,
    /// Current counters and rate.
    pub progress: OperationProgress,
    /// Conflict behavior selected by the caller.
    pub conflict_policy: ConflictPolicy,
    /// Time the job was accepted.
    pub created_at: DateTime<Utc>,
    /// Time planning began.
    pub started_at: Option<DateTime<Utc>>,
    /// Time a terminal state was reached.
    pub completed_at: Option<DateTime<Utc>>,
    /// Entry-scoped failures that did not abort the whole operation.
    pub errors: Vec<OperationEntryError>,
    /// Why the operation failed as a whole; `None` unless it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<OperationFailure>,
    /// Persisted evidence and lifecycle for safely reversing this operation.
    #[serde(default)]
    pub undo: OperationUndo,
    /// Original operation reversed by this job, for audit/history linkage.
    #[serde(default)]
    pub undo_of: Option<OperationId>,
    /// The user asked for every copied file to be verified against its source (task 0302).
    #[serde(default)]
    pub verify_transfer: bool,
    /// Copies that cross providers keep the source's modification time (task 0494).
    #[serde(default = "default_true")]
    pub keep_modified_times: bool,
    /// Copies also carry Windows alternate data streams and explicit access entries (task 0494).
    #[serde(default)]
    pub keep_windows_metadata: bool,
    /// How verification of the copied files went; all zero when it was not requested.
    #[serde(default)]
    pub verification: OperationVerification,
}

/// Why continuing an interrupted copy from its partial was given up (task 0303).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ResumeFallback {
    /// The private partial no longer exists.
    PartialGone,
    /// The source is gone, no longer reports a size, or is shorter than the partial.
    SourceChanged,
    /// The partial's bytes are not a prefix of the source, so it is not this job's data.
    PartialMismatch,
    /// The partial or its source could not be read to prove it, or the provider cannot append.
    Unverifiable,
}

/// What happened when a copy tried to continue from a journaled partial (task 0303).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ResumeOutcome {
    /// The partial was proven to be a prefix of the source and the copy continued after it.
    Resumed {
        /// Bytes that did not have to be transferred again.
        bytes: u64,
    },
    /// Resuming was given up; the partial was discarded and the file copied from the start.
    FellBack(ResumeFallback),
}

/// What verifying one copied file concluded (task 0302).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VerificationOutcome {
    /// The copy was read back and matches its source byte for byte.
    Verified,
    /// The copy differs from its source; it was not published.
    Mismatch,
    /// The destination provider's own hash of the copy equals the hash of the streamed source, so
    /// the copy was not read back (task 0495). Counts as verified.
    VerifiedByProviderHash,
    /// Verification was requested but the providers cannot read the file back.
    NotVerified,
    /// The entry has no content to compare, such as a symbolic link.
    Skipped,
}

/// The most files one operation's verification report names; the rest are only counted.
pub const MAX_VERIFIED_FILES: usize = 200;

/// How one file of a verified transfer was checked (task 0495).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VerificationMethod {
    /// A hash held or computed by the provider equalled the source's.
    ProviderHash,
    /// The copy was read back and matched.
    ReadBack,
    /// The copy could not be checked.
    NotVerified,
}

/// One file of a verification report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifiedFile {
    /// Location of the source file.
    pub source: Location,
    /// How its copy was checked.
    pub method: VerificationMethod,
}

/// Per-outcome counts of the files a transfer verified (task 0302).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationVerification {
    /// Files confirmed identical to their source.
    pub verified: u64,
    /// Of `verified`, the files settled by a hash the destination provider already held, without
    /// reading the copy back (task 0495).
    #[serde(default)]
    pub verified_by_provider_hash: u64,
    /// Files that differed and were not published.
    pub mismatched: u64,
    /// Files the providers could not read back.
    pub not_verified: u64,
    /// Entries with no content to compare.
    pub skipped: u64,
    /// How each published file was checked, at most [`MAX_VERIFIED_FILES`]; unchecked files
    /// take precedence over checked ones.
    #[serde(default)]
    pub files: Vec<VerifiedFile>,
    /// Published files that did not fit into `files`.
    #[serde(default)]
    pub files_omitted: u64,
}

const fn default_true() -> bool {
    true
}

impl OperationVerification {
    /// Counts one more outcome for the file at `source`.
    pub fn record(&mut self, outcome: VerificationOutcome, source: &Location) {
        let method = match outcome {
            VerificationOutcome::Verified => Some(VerificationMethod::ReadBack),
            VerificationOutcome::VerifiedByProviderHash => Some(VerificationMethod::ProviderHash),
            VerificationOutcome::NotVerified => Some(VerificationMethod::NotVerified),
            // A mismatch is not published and is reported as an entry error; a link has nothing
            // to check.
            VerificationOutcome::Mismatch | VerificationOutcome::Skipped => None,
        };
        if let Some(method) = method {
            self.name(VerifiedFile {
                source: source.clone(),
                method,
            });
        }
        if outcome == VerificationOutcome::VerifiedByProviderHash {
            self.verified_by_provider_hash = self.verified_by_provider_hash.saturating_add(1);
        }
        let counter = match outcome {
            VerificationOutcome::Verified | VerificationOutcome::VerifiedByProviderHash => {
                &mut self.verified
            }
            VerificationOutcome::Mismatch => &mut self.mismatched,
            VerificationOutcome::NotVerified => &mut self.not_verified,
            VerificationOutcome::Skipped => &mut self.skipped,
        };
        *counter = counter.saturating_add(1);
    }

    fn name(&mut self, file: VerifiedFile) {
        if self.files.len() < MAX_VERIFIED_FILES {
            self.files.push(file);
            return;
        }
        self.files_omitted = self.files_omitted.saturating_add(1);
        // "Not verified" is what the person needs to see: it displaces a checked file.
        if file.method == VerificationMethod::NotVerified
            && let Some(slot) = self
                .files
                .iter_mut()
                .rev()
                .find(|named| named.method != VerificationMethod::NotVerified)
        {
            *slot = file;
        }
    }

    /// Whether any file was checked or skipped, so there is something to report.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.verified == 0 && self.mismatched == 0 && self.not_verified == 0 && self.skipped == 0
    }
}

impl Operation {
    /// Creates a queued operation with no reported work.
    #[must_use]
    pub fn new(
        kind: OperationKind,
        sources: Vec<EntryRef>,
        destination: Option<Location>,
        conflict_policy: ConflictPolicy,
    ) -> Self {
        Self {
            id: OperationId::new(),
            kind,
            state: OperationState::Queued,
            sources,
            destination,
            progress: OperationProgress::default(),
            conflict_policy,
            created_at: Utc::now(),
            started_at: None,
            completed_at: None,
            errors: Vec::new(),
            failure: None,
            undo: OperationUndo::default(),
            undo_of: None,
            verify_transfer: false,
            keep_modified_times: true,
            keep_windows_metadata: false,
            verification: OperationVerification::default(),
        }
    }

    /// Whether copies also carry Windows streams and access entries (task 0494).
    #[must_use]
    pub const fn with_windows_metadata(mut self, keep: bool) -> Self {
        self.keep_windows_metadata = keep;
        self
    }

    /// Whether a copy across providers keeps the source's modification times (task 0494).
    #[must_use]
    pub const fn with_modified_times(mut self, keep: bool) -> Self {
        self.keep_modified_times = keep;
        self
    }

    /// Requests that every copied file be verified against its source (task 0302).
    #[must_use]
    pub const fn with_verification(mut self, verify: bool) -> Self {
        self.verify_transfer = verify;
        self
    }

    /// Applies a legal lifecycle transition and timestamps lifecycle edges.
    pub fn transition(&mut self, next: OperationState) -> Result<(), TransitionError> {
        if !self.state.can_transition_to(next) {
            return Err(TransitionError {
                from: self.state,
                to: next,
            });
        }

        self.state = next;
        let now = Utc::now();
        if next == OperationState::Planning && self.started_at.is_none() {
            self.started_at = Some(now);
        }

        if next.is_terminal() {
            self.completed_at = Some(now);
        }
        Ok(())
    }
}

/// A conservative identity/revision snapshot used before applying an inverse mutation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryFingerprint {
    /// Stable provider identity observed after the original operation.
    pub entry: EntryRef,
    /// Whether repeated provider inspection proved the entry id stable.
    #[serde(default)]
    pub stable_id: bool,
    /// Entry kind, which must remain unchanged.
    pub kind: EntryKind,
    /// Logical size reported by the provider.
    pub size: Option<u64>,
    /// Last modification timestamp reported by the provider.
    pub modified_at: Option<DateTime<Utc>>,
    /// BLAKE3 content hash used when the provider has no stable identity.
    #[serde(default)]
    pub content_hash: Option<String>,
}

/// A file rewritten in place, with the copy of what it held before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewrittenFile {
    /// The file as the operation left it.
    pub current: EntryFingerprint,
    /// Copy of the earlier content.
    pub backup: Location,
}

/// One inverse mutation retained with a completed operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum UndoAction {
    /// Move an unchanged entry back to its original location.
    MoveBack {
        /// Location occupied before the original operation.
        original: Location,
        /// Fingerprint observed at the original location before mutation.
        original_fingerprint: EntryFingerprint,
        /// Fingerprint at the location produced by the original operation.
        current: EntryFingerprint,
    },
    /// Copy an unchanged entry tree back across providers, then remove the moved output.
    CrossProviderMoveBack {
        /// Location occupied before the original operation.
        original: Location,
        /// Root fingerprint observed before the original operation.
        original_fingerprint: EntryFingerprint,
        /// Root at the destination produced by the original operation.
        current_root: EntryFingerprint,
        /// Every output entry, used to reject modifications anywhere in the tree.
        current_entries: Vec<EntryFingerprint>,
    },
    /// Remove entries created by copy/duplicate, after verifying every fingerprint.
    RemoveCreated {
        /// Created entries, including descendants, in parent-before-child order.
        entries: Vec<EntryFingerprint>,
    },
    /// Remove the copy that took a name and move the file it displaced back (task 0510:
    /// `RenameExisting`). Refused when either file changed since.
    RestoreRenamed {
        /// The new file, at the original name.
        created: EntryFingerprint,
        /// The displaced file, under the name it was moved to.
        moved: EntryFingerprint,
        /// The name the displaced file had.
        original: Location,
    },
    /// Cut a file back to its length before a resumed copy appended to it (task 0510). Refused
    /// when the file changed since the copy.
    TruncateBack {
        /// The file as the copy left it.
        current: EntryFingerprint,
        /// Its length before the copy.
        original_len: u64,
    },
    /// Put back the content of a file edited in place, from the backup copy kept for that purpose
    /// (task 0274). Refused when the edited file changed since.
    RestoreContent {
        /// The edited file as the operation left it.
        current: EntryFingerprint,
        /// Backup copy holding the content from before the edit.
        backup: Location,
    },
    /// Put back the permissions, ownership or attributes an operation changed (task 0258).
    /// Refused when the entry no longer has the values the operation set.
    RestoreAttributes {
        /// The entry whose attributes were changed.
        entry: EntryRef,
        /// The values to put back (only the fields the operation changed are set).
        restore: AttributeChange,
        /// The values the operation set, which the entry must still have.
        applied: AttributeChange,
    },
    /// Put back the XMP properties an operation replaced (task 0518). Refused when the file no
    /// longer holds the values the operation wrote.
    RestoreXmpProperties {
        /// The sidecar or image that was rewritten.
        entry: EntryRef,
        /// The values the operation wrote (`None`: the property was removed).
        written: Vec<(String, Option<String>)>,
        /// The values to put back.
        previous: Vec<(String, Option<String>)>,
        /// The operation created this file.
        created: bool,
    },
    /// Move a renamed note back and put back the links of the notes it rewrote (task 0531).
    /// Refused when any of them changed since.
    RestoreNoteRename {
        /// The location the note had.
        original: Location,
        /// The renamed note as the operation left it.
        current: EntryFingerprint,
        /// The notes whose links were rewritten.
        rewrites: Vec<RewrittenFile>,
    },
    /// Restore a platform-trash entry to its recorded original location.
    RestoreTrash {
        /// Location occupied before trashing.
        original: Location,
        /// Fingerprint at the native trash location returned by the platform.
        trashed: EntryFingerprint,
    },
}

/// Whether an operation can be undone right now, and if not, why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoStatus {
    /// Whether a guarded inverse operation can currently be submitted.
    pub available: bool,
    /// English explanation when unavailable.
    pub reason: Option<String>,
    /// Stable code of `reason` (absent for history written before codes existed).
    pub reason_code: Option<String>,
    /// Active or completed undo operation associated with this one.
    pub operation_id: Option<OperationId>,
}

impl Operation {
    /// Evaluates undo availability for clients (events and history share this projection).
    #[must_use]
    pub fn undo_status(&self) -> UndoStatus {
        use crate::codes::undo;
        if let Some(id) = self.undo.undone_by {
            return UndoStatus {
                available: false,
                reason: Some("This operation has already been undone.".into()),
                reason_code: Some(undo::ALREADY_UNDONE.into()),
                operation_id: Some(id),
            };
        }
        if let Some(id) = self.undo.pending_operation {
            return UndoStatus {
                available: false,
                reason: Some("Undo is already in progress for this operation.".into()),
                reason_code: Some(undo::UNDO_IN_PROGRESS.into()),
                operation_id: Some(id),
            };
        }
        let available = self.undo.plan.is_some()
            && matches!(
                self.state,
                OperationState::Completed | OperationState::CompletedWithWarnings
            );
        if available {
            return UndoStatus {
                available,
                reason: None,
                reason_code: None,
                operation_id: None,
            };
        }
        let (reason, reason_code) = match &self.undo.unavailable_reason {
            Some(reason) => (reason.clone(), self.undo.unavailable_code.clone()),
            None => (
                "This operation cannot currently be undone safely.".into(),
                Some(undo::UNDO_UNSAFE.to_owned()),
            ),
        };
        UndoStatus {
            available,
            reason: Some(reason),
            reason_code,
            operation_id: None,
        }
    }
}

/// Explicit inverse plan persisted with operation history.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoPlan {
    /// Ordered inverse mutations.
    pub actions: Vec<UndoAction>,
}

/// Persisted undo evidence and whether it has already been consumed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationUndo {
    /// Safe inverse plan, absent when the operation cannot be reversed.
    pub plan: Option<UndoPlan>,
    /// English explanation when no plan can be offered (fallback for clients without a code).
    pub unavailable_reason: Option<String>,
    /// Stable code of [`Self::unavailable_reason`] (see [`crate::codes::undo`]); absent in
    /// history written before codes existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unavailable_code: Option<String>,
    /// Undo job currently reserved for this operation.
    pub pending_operation: Option<OperationId>,
    /// Successfully completed undo job.
    pub undone_by: Option<OperationId>,
}

impl Default for OperationUndo {
    fn default() -> Self {
        Self {
            plan: None,
            unavailable_reason: Some(
                "Undo is available only after the operation completes.".into(),
            ),
            unavailable_code: Some(crate::codes::undo::NOT_YET_AVAILABLE.into()),
            pending_operation: None,
            undone_by: None,
        }
    }
}

impl OperationUndo {
    /// Records a safe persisted inverse plan.
    #[must_use]
    pub fn available(plan: UndoPlan) -> Self {
        Self {
            plan: Some(plan),
            unavailable_reason: None,
            unavailable_code: None,
            pending_operation: None,
            undone_by: None,
        }
    }

    /// Records why no safe inverse can be offered: a stable [`crate::codes::undo`] code plus its
    /// English fallback text.
    #[must_use]
    pub fn unavailable(code: &str, reason: impl Into<String>) -> Self {
        Self {
            plan: None,
            unavailable_reason: Some(reason.into()),
            unavailable_code: Some(code.to_owned()),
            pending_operation: None,
            undone_by: None,
        }
    }
}

/// One non-fatal per-entry operation failure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationEntryError {
    /// Entry that could not be processed.
    pub entry: EntryRef,
    /// Sanitized provider/application error (English fallback for clients without `code`).
    pub message: String,
    /// Stable machine-readable code clients map to localised text; `None` for uncoded failures.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// Structured values the localised text interpolates (names, counts, byte sizes).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
}

impl OperationEntryError {
    /// An uncoded failure carrying only its English message.
    #[must_use]
    pub fn new(entry: EntryRef, message: impl Into<String>) -> Self {
        Self {
            entry,
            message: message.into(),
            code: None,
            params: BTreeMap::new(),
        }
    }

    /// Attaches the stable code clients localise.
    #[must_use]
    pub fn with_code(mut self, code: impl Into<String>) -> Self {
        self.code = Some(code.into());
        self
    }

    /// A provider failure, coded with the provider-neutral [`fm_vfs::VfsError::code`].
    #[must_use]
    pub fn from_vfs(entry: EntryRef, error: &fm_vfs::VfsError) -> Self {
        let failure = Self::new(entry, error.to_string()).with_code(error.code());
        match error {
            fm_vfs::VfsError::Io { message }
            | fm_vfs::VfsError::AuthenticationFailed { message } => {
                failure.with_param("detail", message)
            }
            _ => failure,
        }
    }

    /// Adds one structured interpolation value.
    #[must_use]
    pub fn with_param(mut self, key: &str, value: impl ToString) -> Self {
        self.params.insert(key.to_owned(), value.to_string());
        self
    }
}

/// Operation lifecycle states from specification §17.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OperationState {
    /// Waiting for a scheduler permit.
    Queued,
    /// Enumerating work and computing totals.
    Planning,
    /// Performing mutations.
    Running,
    /// Cooperatively paused.
    Paused,
    /// Waiting for a user confirmation or conflict decision.
    WaitingForConflictResolution,
    /// Cancellation requested; finishing the current safe unit.
    Cancelling,
    /// Cancelled without a partial destination file.
    Cancelled,
    /// Finished successfully.
    Completed,
    /// Finished with non-fatal warnings.
    CompletedWithWarnings,
    /// Finished unsuccessfully.
    Failed,
    /// Recovered after the backend stopped before a terminal transition.
    Interrupted,
}

impl OperationState {
    /// Whether this state may legally advance to `next`.
    #[must_use]
    pub const fn can_transition_to(self, next: Self) -> bool {
        use OperationState::{
            Cancelled, Cancelling, Completed, CompletedWithWarnings, Failed, Paused, Planning,
            Queued, Running, WaitingForConflictResolution,
        };
        matches!(
            (self, next),
            (Queued, Planning | Cancelling | Failed)
                | (
                    Planning,
                    Running | WaitingForConflictResolution | Cancelling | Failed
                )
                | (
                    Running,
                    Paused
                        | WaitingForConflictResolution
                        | Cancelling
                        | Completed
                        | CompletedWithWarnings
                        | Failed
                )
                | (Paused, Running | Cancelling | Failed)
                | (WaitingForConflictResolution, Running | Cancelling | Failed)
                | (Cancelling, Cancelled | Failed)
        )
    }

    /// Whether no further transition is permitted.
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Cancelled
                | Self::Completed
                | Self::CompletedWithWarnings
                | Self::Failed
                | Self::Interrupted
        )
    }
}

/// Initial operation kinds from specification §17.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OperationKind {
    /// Package selected entries into an archive.
    CreateArchive,
    /// Package selected entries into an archive and remove the originals on success.
    MoveToArchive,
    /// Create a directory.
    CreateDirectory,
    /// Create an empty file.
    CreateFile,
    /// Create a symbolic link, junction, or shell shortcut.
    CreateLink,
    /// Rename one entry.
    Rename,
    /// Copy entries.
    Copy,
    /// Move entries.
    Move,
    /// Duplicate entries.
    Duplicate,
    /// Send entries to trash.
    Trash,
    /// Permanently delete entries.
    Delete,
    /// Safely reverse a completed operation.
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
    /// Batch image transforms (task 0536).
    TransformImages,
    /// PDF tools (task 0537).
    EditPdf,
    /// Rewriting audio tags (task 0538).
    EditAudioTags,
    /// Compress CBR and CBZ comics (task 0562).
    CompressComics,
    /// Sending files to a paired device on the local network (task 0453).
    LanSend,
    /// Receiving files a paired device offered (task 0453).
    LanReceive,
    /// Commits what is staged in a working tree (task 0526).
    GitCommit,
    /// Fast-forward the current git branch from its upstream (task 0331).
    GitPull,
    /// Push the current git branch to its upstream (task 0331).
    GitPush,
}

/// Observable progress for one operation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OperationProgress {
    /// Completed plan items.
    pub completed_items: u64,
    /// Planned item count, if feasible to compute.
    pub total_items: Option<u64>,
    /// Completed payload bytes.
    pub completed_bytes: u64,
    /// Planned payload bytes, if feasible to compute.
    pub total_bytes: Option<u64>,
    /// Entry currently being processed.
    pub current_entry: Option<EntryRef>,
    /// Exponentially smoothed transfer rate.
    pub bytes_per_second: Option<u64>,
}

/// Conflict policies from specification §17.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConflictPolicy {
    /// Ask the user.
    #[default]
    Ask,
    /// Skip a conflicting source.
    Skip,
    /// Replace an existing destination of the same entry kind.
    Overwrite,
    /// Generate a non-conflicting destination name.
    RenameNew,
    /// Keep whichever entry is newer.
    KeepNewer,
    /// Replace a file only when the destination is older than the source; skip it otherwise
    /// (task 0510). Directories are merged.
    OverwriteOlder,
    /// Replace a file only when its size differs from the source, which re-copies broken files
    /// (task 0510). Directories are merged.
    OverwriteIfSizeDiffers,
}

/// Metadata shown to a user before choosing how to resolve a collision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictEntry {
    /// Display name of the entry.
    pub name: String,
    /// Entry kind used to reject unsafe cross-kind replacement.
    pub kind: EntryKind,
    /// Logical size in bytes, when the provider reports it.
    pub size: Option<u64>,
    /// Last modification time, when the provider reports it.
    pub modified_at: Option<DateTime<Utc>>,
}

/// One item-scoped collision awaiting an engine-owned decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationConflict {
    /// Stable identifier retained while the item is pending.
    pub id: String,
    /// Source metadata.
    pub source: ConflictEntry,
    /// Existing destination metadata.
    pub destination: ConflictEntry,
}

/// A user-selectable resolution passed back to the conflicting executor item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictResolution {
    /// Skip this source item.
    Skip,
    /// Replace the same-kind destination.
    Overwrite,
    /// Choose a duplicate-style destination name.
    RenameNew,
    /// Rename the existing destination out of the way and give the new item the name (task 0510).
    RenameExisting,
    /// Continue a destination that is the start of the source: its prefix is proven identical,
    /// then the rest is appended (task 0510).
    Resume,
}

/// A rejected operation lifecycle transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("illegal operation state transition from {from:?} to {to:?}")]
pub struct TransitionError {
    /// Current state.
    pub from: OperationState,
    /// Requested state.
    pub to: OperationState,
}

#[cfg(test)]
mod entry_error_tests {
    use super::OperationEntryError;

    #[test]
    fn history_written_before_codes_existed_still_loads() {
        let legacy = serde_json::json!({
            "entry": {
                "id": "00000000-0000-0000-0000-000000000001",
                "location": {"provider_id": "local", "uri": "file:///tmp/x"}
            },
            "message": "boom"
        });
        let parsed: Result<OperationEntryError, _> = serde_json::from_value(legacy);
        let error = parsed.expect("legacy entry error deserialises");
        assert_eq!(error.message, "boom");
        assert_eq!(error.code, None);
        assert!(error.params.is_empty());
    }
}

#[cfg(test)]
mod verification_report_tests {
    use super::*;

    fn file(index: usize) -> Location {
        Location::parse(&format!("memory:///f{index}")).expect("location")
    }

    #[test]
    fn each_file_is_named_with_its_method_and_unchecked_ones_survive_the_cap() {
        let mut report = OperationVerification::default();
        report.record(VerificationOutcome::VerifiedByProviderHash, &file(0));
        report.record(VerificationOutcome::Mismatch, &file(1));
        report.record(VerificationOutcome::Skipped, &file(2));
        for index in 3..MAX_VERIFIED_FILES + 3 {
            report.record(VerificationOutcome::Verified, &file(index));
        }
        report.record(VerificationOutcome::NotVerified, &file(9999));

        assert_eq!(report.files.len(), MAX_VERIFIED_FILES);
        assert_eq!(report.files[0].method, VerificationMethod::ProviderHash);
        assert_eq!(report.files[0].source, file(0));
        assert!(
            report.files.iter().any(|named| named.source == file(9999)
                && named.method == VerificationMethod::NotVerified)
        );
        assert_eq!(report.files_omitted, 2);
        assert_eq!(report.verified, MAX_VERIFIED_FILES as u64 + 1);
    }
}
