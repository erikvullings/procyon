//! Operation planner tests, grouped by concern; shared fixtures live here.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use fm_domain::{EntryId, EntryKind, Location, ProviderId};
use fm_operations::{
    ExecutionError, ExecutionOutcome, Operation, OperationExecutor, OperationProgressReporter,
    PauseToken, journal::SourceRevision,
};
use fm_platform::PlatformCapabilities;
use fm_settings::Settings;
use fm_transport_dto::{
    ArchiveFormatDto, OperationKindDto, StartOperationRequestDto, SymlinkPolicyDto,
};
use fm_vfs::{
    CopyCommitOptions, EntryRef, FileSystemProvider, ListOptions, ProviderCapabilities,
    ProviderRegistry, RemoveOptions, TransferCapabilities, WriteOptions,
};
use tokio_util::sync::CancellationToken;

use super::archive::ArchiveCreationFormat;
use super::copy::CopyExecutor;
use super::copy_compare::{CopyComparison, compare_copy};
use super::group::CopyGroupExecutor;
use super::plan::OperationPlanner;
use super::transfer_plan::{MoveStrategy, TransferPlan, TransferStrategy};
use fm_vfs::TransferEndpoint;

struct NoTrashPlatform;

impl fm_platform::PlatformAdapter for NoTrashPlatform {
    fn capabilities(&self) -> PlatformCapabilities {
        PlatformCapabilities::empty()
    }
}

fn make_planner() -> (OperationPlanner, ProviderRegistry) {
    let providers = ProviderRegistry::new();
    let platform: Arc<dyn fm_platform::PlatformAdapter> = Arc::new(NoTrashPlatform);
    let settings = Arc::new(Mutex::new(Settings::default()));
    let planner = OperationPlanner::new(
        providers.clone(),
        platform,
        settings,
        PathBuf::from("/tmp/audit.jsonl"),
        Arc::new(AtomicBool::new(false)),
    );
    (planner, providers)
}

fn empty_request() -> StartOperationRequestDto {
    StartOperationRequestDto {
        operation_type: OperationKindDto::Copy,
        sources: Vec::new(),
        destination: None,
        name: None,
        conflict_policy: fm_transport_dto::OperationConflictPolicyDto::Ask,
        symlink_policy: SymlinkPolicyDto::CopyLink,
        archive_format: None,
        archive_compression_level: None,
        archive_options: None,
        create_intermediate_directories: false,
        initial_content: None,
        source_url: None,
        skip_space_check: false,
        image_metadata_edit: None,
        photo_write_back: None,
        photo_culling: None,
        attribute_change: None,
        split_file: None,
        geo_transform: None,
        image_transform: None,
        pdf_edit: None,
        audio_tag_edit: None,
        comic_compression: None,
        git_commit: None,
        override_read_only: false,
        link: None,
        verify_transfer: false,
        keep_modified_times: None,
        keep_windows_metadata: None,
        allow_partial: false,
        permanent_delete_confirmed: false,
        destinations: Vec::new(),
    }
}

/// Capabilities of a backend that can clone and rename entirely on its own
/// server (the local filesystem's shape).
fn native(endpoint: &str) -> TransferCapabilities {
    TransferCapabilities {
        endpoint: TransferEndpoint::new(endpoint),
        server_side_copy: true,
        server_side_move: true,
        sized_upload: false,
        resumable_download: false,
        random_read: true,
        random_write: false,
        tuning: fm_vfs::StreamTuning::DEFAULT,
    }
}

fn leftover_partials(directory: &std::path::Path) -> usize {
    std::fs::read_dir(directory)
        .expect("list destination")
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(".fm-copy-"))
        .count()
}

fn copy_only_executor(
    source_provider: Arc<dyn FileSystemProvider>,
    destination_provider: Arc<dyn FileSystemProvider>,
    source_location: Location,
    destination_directory: Location,
    destination_sized_upload: bool,
) -> CopyExecutor {
    CopyExecutor {
        check_capacity: true,
        skip_space_check: false,
        archive_reader: None,
        space_note: Arc::new(Mutex::new(None)),
        resume_hints: Arc::default(),
        source_provider,
        destination_provider,
        destination_directory,
        temporary: Mutex::default(),
        planned: Mutex::new(HashMap::new()),
        directories: Mutex::new(Vec::new()),
        symlink_policy: SymlinkPolicyDto::CopyLink,
        root_name: Mutex::new(None),
        source_override: Some(source_location),
        continue_on_error: false,
        completed_root_destination: Mutex::new(None),
        created_destinations: Mutex::new(Vec::new()),
        replaced_existing: AtomicBool::new(false),
        claimed: Default::default(),
        copied_from: Default::default(),
        resumed_destinations: Mutex::new(Vec::new()),
        renamed_existing: Mutex::new(Vec::new()),
        durable: false,
        aliases: Default::default(),
        transfer: TransferPlan {
            strategy: TransferStrategy::DirectStream,
            move_strategy: MoveStrategy::CopyThenDelete,
            same_endpoint: false,
            destination_sized_upload,
            tuning: fm_vfs::StreamTuning::DEFAULT,
        },
    }
}

/// Reporter that records what the copy announces to the transfer journal.
#[derive(Default)]
struct JournalingReporter {
    enabled: bool,
    partials: Mutex<Vec<(Location, Location, Location)>>,
    revisions: Mutex<Vec<(Location, SourceRevision)>>,
    verifications: Mutex<Vec<fm_operations::VerificationOutcome>>,
    resumes: Mutex<Vec<fm_operations::ResumeOutcome>>,
    reported_bytes: std::sync::atomic::AtomicU64,
}

impl OperationProgressReporter for JournalingReporter {
    fn note_verification(&self, outcome: fm_operations::VerificationOutcome) {
        self.verifications.lock().unwrap().push(outcome);
    }

    fn note_resume(&self, outcome: fm_operations::ResumeOutcome) {
        self.resumes.lock().unwrap().push(outcome);
    }

    fn report_bytes(&self, additional_bytes: u64) {
        self.reported_bytes
            .fetch_add(additional_bytes, std::sync::atomic::Ordering::SeqCst);
    }

    fn journaling(&self) -> bool {
        self.enabled
    }

    fn note_partial(&self, source: &Location, partial: &Location, destination: &Location) {
        self.partials
            .lock()
            .unwrap()
            .push((source.clone(), partial.clone(), destination.clone()));
    }

    fn note_source_revision(&self, source: &Location, revision: SourceRevision) {
        self.revisions
            .lock()
            .unwrap()
            .push((source.clone(), revision));
    }
}

mod cancellation;
mod capacity;
mod conflict_policies;
mod journaling;
mod live;
mod move_keeps_source;
mod native_copy;
mod planning;
mod providers;
mod resume;
mod sized_writes;
mod transfer_benchmark;
mod verification;
