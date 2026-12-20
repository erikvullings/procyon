//! An agent harness: typed tools in a registry, one turn loop for endpoints that call tools
//! natively and for those that need the text protocol, and skills (`SKILL.md` folders, plus notes
//! as virtual skills) loaded on demand.
//!
//! # Adding a tool
//!
//! One [`TypedTool`] implementation and one [`ToolRegistry::register`] line. The argument schema is
//! derived from the `Args` type, the prompt section and native tool specs are generated from the
//! registry, and arguments that do not fit get a uniform error back to the model.
//!
//! ```
//! use fm_agent::{ToolContext, ToolEffect, ToolOutcome, ToolRegistry, Typed, TypedTool};
//! use schemars::JsonSchema;
//! use serde::Deserialize;
//!
//! #[derive(Deserialize, JsonSchema)]
//! struct ShoutArgs {
//!     /// The text to shout.
//!     text: String,
//! }
//!
//! struct Shout;
//!
//! #[async_trait::async_trait]
//! impl<I: Send + 'static> TypedTool<I> for Shout {
//!     type Args = ShoutArgs;
//!     fn name(&self) -> &'static str { "shout" }
//!     fn description(&self) -> &'static str { "Shouts the text." }
//!     fn effect(&self) -> ToolEffect { ToolEffect::ReadOnly }
//!     async fn run_typed(&self, _: &ToolContext<'_>, args: ShoutArgs) -> ToolOutcome<I> {
//!         ToolOutcome::output("Shouted", args.text.to_uppercase())
//!     }
//! }
//!
//! let mut registry = ToolRegistry::<()>::new();
//! registry.register(Typed(Shout));
//! assert!(registry.prompt_section().contains("shout: Shouts the text."));
//! ```
//!
//! # Giving a tool a capability
//!
//! The slots of [`ToolContext`] (files, notes, skills, side model, changes, web, commands,
//! sources) belong to the tools this crate ships. A capability of your own needs no edit to it:
//! pass it to the tool's constructor (registries are built per request), or add it to
//! [`Extensions`], which hosts put on the context, and read it with [`ToolContext::require`]. A
//! missing one gives the model a clear error.
//!
//! ```
//! use fm_agent::{Extensions, MissingCapability, SkillCatalogue, ToolContext, ToolOutcome};
//!
//! struct Git(&'static str);
//!
//! let extensions = Extensions::new().with(Git("main"));
//! let skills = SkillCatalogue::default();
//! let mut ctx = ToolContext::new(&skills);
//! assert!(ctx.require::<Git>().is_err());
//! ctx.extensions = Some(&extensions);
//! assert_eq!(ctx.require::<Git>().unwrap().0, "main");
//! let _: ToolOutcome<()> = MissingCapability { capability: "Git" }.outcome();
//! ```
//!
//! # Running a turn
//!
//! The host implements [`TurnHost`] (its model and its conversation) and calls [`run_turn`]. A turn
//! ends with an answer, or with an *interrupt*: a host-defined value a tool returns when the person
//! must act (approve a command, review a draft). Interrupts are the registry's type parameter `I`;
//! the built-in tools that interrupt need `I: From<CommandRequest>` or `I: From<NoteProposal>`.

mod ask;
mod cassette;
mod change;
mod checkpoint;
mod command_effects;
mod compact;
mod custom;
mod edit;
mod exec;
mod file_changes;
mod footprint;
mod frontmatter;
mod hooks;
mod instructions;
mod lessons;
mod message;
mod notes;
mod outcome;
mod output;
mod packs;
mod patch;
mod paths;
mod plan;
mod policy;
mod protocol;
mod redact;
mod registry;
mod reply;
#[cfg(feature = "run-code")]
mod run_code;
mod schema_check;
mod signal;
mod skill_tools;
mod skills;
mod source;
mod store;
mod stream;
mod subagent;
mod summarize;
mod text;
mod tool;
mod tools;
mod trajectory;
mod turn;
mod usage;
mod web;

pub use self::ask::{MAX_QUESTION_OPTIONS, Question};
pub use self::cassette::{
    CASSETTE_VERSION, Cassette, CassetteError, Exchange, Recorder, ReplayError, ReplayHost,
    RequestKey,
};
pub use self::change::{FileChange, fingerprint};
pub use self::checkpoint::{
    Checkpoint, CheckpointLog, FileSnapshot, MAX_CHECKPOINT_BYTES, MAX_CHECKPOINT_TURNS,
    RewindConflict, RewindFiles, RewindReport, rewind,
};
pub use self::command_effects::{
    CommandAssessment, CommandEffects, CommandSite, DangerKind, RuleRefusal, ScriptEffects,
    ScriptLanguage, ScriptText, assess, danger_of, effects_of, harmless_in_sandbox, is_one_command,
    is_open_ended, rule_refusal, script_files,
};
pub use self::compact::{
    COMPACT_AT_PERCENT, COMPACTED_INTRO, COMPACTION_FAILED, COMPACTION_PROGRESS, Compaction,
    CompactionOutcome, KEEP_AFTER_COMPACTING_PERCENT, TURN_COMPACT_SYSTEM, TurnShrink, compact,
    compact_history, compact_when, compaction_cut, compaction_due, needs_compaction, shrink_turn,
    summarised_step, summarize_conversation, visible_messages,
};
pub use self::custom::{CustomEntry, CustomKind, MAX_CUSTOM_BYTES, discover_custom};
pub use self::edit::{
    EditError, EditFile, EditMatch, EditRequest, EditsError, MAX_EDIT_TEXT_BYTES,
    MAX_EDITED_FILE_BYTES, MAX_EDITS_PER_CALL, MultiEdit, apply_edit, apply_edits, match_edit,
    try_edits,
};
pub use self::exec::{
    CommandRunner, DEFAULT_EXEC_TIMEOUT_SECS, Exec, ExecRequest, MAX_COMMAND_CHARS,
    MAX_EXEC_TIMEOUT_SECS, ProcessOutput, ProcessStop, SandboxProfile, register_exec,
};
pub use self::file_changes::{
    ApprovalKind, FileApproval, FileChanges, RuleProposal, WriteFile, register_file_changes,
};
pub use self::footprint::{Footprint, Scope, normalize_footprint_path};
pub use self::hooks::{AfterTool, BeforeTool, Hook, HookCall, HookError, OnPrompt, TurnEndInfo};
pub use self::instructions::{
    INSTRUCTION_FILE_NAMES, InstructionFile, InstructionSource, MAX_INSTRUCTION_BYTES,
    instruction_candidates, instructions_section, read_instructions,
};
pub use self::lessons::{
    CONTENT_FIELDS, Candidate, DEFAULT_MAX_ACTIVE, DEFAULT_MAX_LESSONS, DEFAULT_MAX_TOKENS,
    DEFAULT_MIN_USES, DUPLICATE_THRESHOLD, Injection, InjectionBudget, Lesson, LessonDraft,
    LessonError, LessonSource, LessonStatus, MAX_ARGUMENT_CHARS, MAX_DO_CHARS, MAX_ERROR_CHARS,
    MAX_PERSON_CHARS, MAX_SLUG_CHARS, MAX_WHEN_CHARS, Recovery, RecoveryInput, RecoveryOutcome,
    ReflectionPrompt, ReflectionRequest, RetirementPolicy, ToolBaseline, detect_recoveries,
    enforce_cap, filter_arguments, find_duplicate, keyword_overlap, lesson_draft_schema, merge,
    record_outcome, retire_if_worse, select_lessons, similarity, slug, turn_succeeded,
};
pub use self::message::{
    ImagePart, MAX_IMAGE_BYTES, MAX_RESULT_IMAGES, Message, NOT_RUN_RESULT, OMITTED_NOTE,
    ToolCallRecord, fit_messages, not_run_limit_result, render_text,
};
pub use self::notes::{NoteKind, NoteProposal, NoteToolCall, NotesAccess};
pub use self::outcome::{CallOutcome, CallReport, CallTally};
pub use self::output::{DEFAULT_OUTPUT_TOOL, OutputHandle, OutputNameTaken, extract_json_object};
pub use self::packs::{
    AskPersonPack, CompletePack, DisclosedSourcesPack, ExecPack, FileChangesPack, FilesPack,
    NotesPack, PackPolicy, PlanPack, RunCodePack, RunCommandPack, SkillsPack, SourcesPack,
    SubAgentsPack, ToolPack, WebPack,
};
pub use self::patch::{
    ApplyPatch, FilePatch, Hunk, MAX_PATCH_BYTES, MAX_PATCH_FILES, PatchError, parse_patch,
};
pub use self::paths::{is_credential_folder, is_secret_name};
pub use self::plan::{PlanBoard, TodoItem, TodoStatus};
pub use self::policy::{
    CallFacts, Permission, PermissionGate, PermissionMode, PermissionRequest, PermissionRule,
    Policy, ToolClass, Verdict, conflicts_with_rules, generalize_call, glob_matches, rule_key,
};
pub use self::protocol::{
    native_tool_call_line, repair_tool_arguments, split_native_text, tool_call_line,
};
pub use self::redact::redact_secrets;
pub use self::registry::{ParsedCall, ToolCalling, ToolRegistry, ToolSpec, compose_system_prompt};
pub use self::reply::{FinishReason, ModelReply, NativeCall, Reasoning, RetryNotice};
pub use self::schema_check::UNSUPPORTED_KEYWORDS;
pub use self::signal::{Repair, TurnSignal, UNKNOWN_TOOL};
pub use self::skills::{
    NoteSkill, Skill, SkillCatalogue, SkillFileError, SkillIndex, SkillLocation, SkillRoots,
    SkillSource,
};
pub use self::source::{
    Disclosure, Generation, Installed, LoadedTools, MAX_SOURCE_RESULT_BYTES, Refresh, SourceCall,
    SourceError, SourceGate, SourceRegistry, SourceRegistryError, SourceTool, ToolSource,
    UNTRUSTED_RESULTS_NOTE,
};
pub use self::store::{
    LOCAL_STORE_ID, LocalStore, SkillStore, StoreEntry, StoreEntryKind, StoreHandle, StoreMetadata,
    file_name, join_path, relative_to,
};
pub use self::subagent::SubAgents;
pub use self::summarize::{MAX_SUMMARY_PARTS, SideModel, SideModelError, WholeText};
pub use self::text::{newest_bytes, truncate_to_bytes};
pub use self::tool::{
    AgentTool, ArgumentError, DocumentError, Extensions, FileTools, MissingCapability,
    SkillDocuments, ToolContext, ToolEffect, ToolOutcome, ToolOutput, Typed, TypedTool, schema_for,
};
pub use self::tools::CommandRequest;
pub use self::trajectory::{
    ATIF_VERSION, AgentInfo, Atif, AtifAgent, AtifFinalMetrics, AtifMetrics, AtifObservation,
    AtifResult, AtifStep, AtifToolCall, TimedEvent, Trajectory, TrajectoryEnd, TrajectoryError,
    TrajectoryEvent, TrajectoryRecorder, TrajectoryTotals,
};
pub use self::turn::{
    CUT_OFF_NOTE, CompactReason, Compacted, ContinueNudge, ModelProfile, NoSink, REPLY_ENDED_NOTE,
    ReplySink, StructuredEnd, TurnEnd, TurnEvent, TurnHost, TurnOptions, announces_more_work,
    run_structured_turn, run_turn,
};
pub use self::usage::{
    TokenUsage, UsageReport, UsageTally, estimate_tokens, needs_compaction_by_tokens,
};
pub use self::web::{
    MAX_PAGE_TEXT_BYTES, MAX_SEARCH_RESULTS, SearchHit, WebAccess, WebError, WebFetch, WebPage,
    WebSearch, WebSearchTool, url_problem,
};

/// The read-only tools: files (`list_dir`, `read_file`, `grep`, `glob`, and `summarize_file`, which
/// summarises a document in a model call of its own), notes (`search_notes`,
/// `read_note`, and the `propose_note*` drafts the person reviews), skills (`read_skill`,
/// `read_skill_file`) and `web_fetch`. Nothing here writes or runs anything. Hosts build their
/// registry from [`ToolPack`]s instead.
pub fn read_only_registry<I>() -> ToolRegistry<I>
where
    I: From<NoteProposal> + Send + 'static,
{
    let policy = PackPolicy {
        web: true,
        ..PackPolicy::default()
    };
    ToolRegistry::from_packs(
        &[&FilesPack::default(), &NotesPack, &SkillsPack, &WebPack],
        &policy,
    )
    .0
}

/// [`read_only_registry`] plus `run_command`, which asks the person to run one line in their
/// terminal.
pub fn command_registry<I>() -> ToolRegistry<I>
where
    I: From<NoteProposal> + From<CommandRequest> + Send + 'static,
{
    let mut registry = read_only_registry();
    RunCommandPack.install(&mut registry, &PackPolicy::default());
    registry
}

#[cfg(test)]
mod tests;
