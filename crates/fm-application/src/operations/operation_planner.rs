//! Operation planning: resolve providers, check capabilities, construct executors.
//!
//! Concentrates all provider resolution and executor construction logic that was
//! previously inline in `FileManagerService::start_operation()`. The planner is
//! stateless per-call and testable without bootstrapping the full service.
//!
//! The interface is [`OperationPlanner`] plus a few helpers shared with other
//! operation kinds; everything else is implementation, split by concern:
//!
//! | Module | Contents |
//! | --- | --- |
//! | `plan` | [`OperationPlanner`]: request validation, provider resolution, executor construction |
//! | `transfer_plan` | Cross-provider strategy selection (server-side vs streamed, task 0108) |
//! | `create_rename` | Create directory/file and (group) rename executors |
//! | `copy` | [`CopyExecutor`](copy::CopyExecutor) plan/finish/undo, the copy state it owns |
//! | `copy_item` | Executing one copy item: conflicts, resume (0303), streaming, verification |
//! | `copy_compare` | Byte comparison of a finished copy with its source (0302) |
//! | `capacity` | Disk-space preflight for copies (0272) |
//! | `moves` | [`FilingGuard`] and the move executor (rename or copy-then-delete) |
//! | `group` | Multi-source copy, move and duplicate executors |
//! | `companion_executor` | Widens a request with the companions (sidecars) of its sources (task 0432) |
//! | `delete` | Permanent delete (audited) and trash executors |
//! | `archive` | Archive creation executor and format inference |
//! | `undo` | Undo executors, including undo guarded by a filing redo |
//! | `fingerprint` | Entry fingerprints used for undo safety |
//! | `conflicts` | Conflict naming/resolution helpers shared with other operations |
//! | `errors` | Mapping provider/platform/stream errors to execution errors |
//!
//! Locks: every `Mutex` here is a `std::sync::Mutex` guarding per-executor state for
//! the lifetime of one operation; guards never span an `.await` (executor futures must be
//! `Send`, which the compiler enforces). Each module's header names the locks it owns.

mod alias;
mod archive;
mod archive_staging;
mod capacity;
mod companion_executor;
mod conflicts;
mod copy;
mod copy_compare;
mod copy_item;
mod create_rename;
mod delete;
mod download;
mod errors;
pub(crate) mod fingerprint;
mod group;
mod moves;
mod new_file;
mod plan;
mod rename_plan;
mod rename_validation;
mod source_digests;
mod stream_pipeline;
mod transfer_plan;
mod undo;

pub(crate) use companion_executor::{CompanionExecutor, may_have_companions, transfer_of};
pub(crate) use conflicts::{conflict_error, copy_name, effective_resolution};
pub(crate) use fingerprint::fingerprint;
pub(crate) use moves::FilingGuard;
pub(crate) use plan::OperationPlanner;
pub(crate) use rename_validation::validate_rename_batch;

#[cfg(test)]
mod tests;
