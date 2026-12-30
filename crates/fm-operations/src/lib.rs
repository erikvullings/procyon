//! Cancellable, provider-neutral file-operation jobs.
//!
//! The engine owns lifecycle, planning, scheduling, safety checks and event
//! publication. Concrete filesystem mutations are added independently by
//! tasks 0037 through 0044.

pub mod codes;
pub mod journal;
mod model;
mod naming;
mod pause;
mod progress;
pub mod retry;
mod safety;
mod scheduler;

pub use model::{
    ConflictEntry, ConflictPolicy, ConflictResolution, EntryFingerprint, MAX_VERIFIED_FILES,
    Operation, OperationConflict, OperationEntryError, OperationFailure, OperationKind,
    OperationProgress, OperationState, OperationUndo, OperationVerification, ResumeFallback,
    ResumeOutcome, RewrittenFile, TransitionError, UndoAction, UndoPlan, UndoStatus,
    VerificationMethod, VerificationOutcome, VerifiedFile,
};
pub use naming::duplicate_name;
pub use pause::PauseToken;
pub use progress::ProgressPublisher;
pub use safety::{CycleDetector, EntryType, SafetyError, validate_paths, validate_replacement};
pub use scheduler::{
    CodedFailure, ExecutionError, ExecutionOutcome, OperationExecutor, OperationPlan,
    OperationProgressReporter, OperationSnapshotObserver, PlanItem, Scheduler, SchedulerError,
};
