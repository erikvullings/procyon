//! An agent harness: typed tools in a registry, one turn loop for endpoints that call tools
//! natively and for those that need the text protocol, and skills (`SKILL.md` folders, plus notes
//! as virtual skills) loaded on demand.
//!
//! # Three entry points
//!
//! 1. **A registry**: [`ToolRegistry`], built from [`ToolPack`]s under a [`PackPolicy`] (or by
//!    registering your own [`TypedTool`]s).
//! 2. **A host**: implement [`TurnHost`] (your model call and your conversation store).
//! 3. **A turn**: [`run_turn`] with a [`ToolContext`] (what the tools may use) and [`TurnOptions`]
//!    (bounds, the permission [`Policy`], hooks).
//!
//! The root holds this core. Larger self-contained parts live in their own public modules:
//! [`lessons`], [`os_sandbox`], [`command_effects`], [`compact`], [`trajectory`], [`cassette`], [`checkpoint`],
//! [`instructions`], [`custom`], [`patch`], [`edit`], [`store`], [`output`], [`protocol`],
//! [`paths`], [`schema_check`] and [`text`]; tuning constants stay beside the code they tune.
//!
//! # Adding a tool
//!
//! One [`TypedTool`] implementation and one [`ToolRegistry::register`] line. The argument schema is
//! derived from the `Args` type, the prompt section and native tool specs are generated from the
//! registry, and arguments that do not fit get a uniform error back to the model.
//!
//! ```
//! use sendril_agent::{ToolContext, ToolEffect, ToolOutcome, ToolRegistry, Typed, TypedTool};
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
//! use sendril_agent::{Extensions, MissingCapability, SkillCatalogue, ToolContext, ToolOutcome};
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
pub mod cassette;
mod change;
pub mod checkpoint;
pub mod command_effects;
pub mod compact;
pub mod custom;
pub mod dialect;
pub mod edit;
pub mod evaluation;
mod exec;
mod file_changes;
mod footprint;
mod frontmatter;
mod hooks;
mod images;
pub mod instructions;
pub mod lessons;
mod message;
mod notes;
pub mod os_sandbox;
mod outcome;
pub mod output;
mod packs;
pub mod patch;
pub mod paths;
#[cfg(feature = "pdf")]
pub mod pdf;
mod plan;
mod policy;
mod process;
pub mod protocol;
mod redact;
mod registry;
mod reply;
#[cfg(feature = "run-code")]
mod run_code;
pub mod schema_check;
mod signal;
mod skill_tools;
mod skills;
mod source;
pub mod store;
mod stream;
mod subagent;
mod summarize;
pub mod text;
mod tool;
mod tools;
pub mod trajectory;
mod turn;
mod usage;
mod web;

pub use self::ask::{MAX_QUESTION_OPTIONS, Question};
pub use self::change::{FileChange, fingerprint};
pub use self::dialect::{Dialect, DialectTool};
pub use self::exec::{
    CommandRunner, DEFAULT_EXEC_TIMEOUT_SECS, Exec, ExecLimits, ExecRequest, FinishedProcess,
    MAX_COMMAND_CHARS, MAX_EXEC_TIMEOUT_SECS, ProcessOutput, ProcessStop, SandboxProfile,
    register_exec, register_exec_with,
};
pub use self::file_changes::{
    ApprovalKind, FileApproval, FileChanges, RuleProposal, WriteFile, register_file_changes,
    register_file_ops,
};
pub use self::footprint::{Footprint, Scope, normalize_footprint_path};
pub use self::hooks::{AfterTool, BeforeTool, Hook, HookCall, HookError, OnPrompt, TurnEndInfo};
pub use self::message::{
    ImagePart, MAX_IMAGE_BYTES, MAX_RESULT_IMAGES, Message, NOT_RUN_RESULT, OMITTED_NOTE,
    ToolCallRecord, fit_messages, not_run_limit_result, render_text,
};
pub use self::notes::{NoteKind, NoteProposal, NoteToolCall, NotesAccess};
pub use self::outcome::{CallOutcome, CallReport, CallTally};
pub use self::packs::{
    AskPersonPack, CompletePack, DisclosedSourcesPack, ExecPack, FileChangesPack, FileOpsPack,
    FilesPack, NotesPack, PackPolicy, PlanPack, RunCodePack, RunCommandPack, SkillsPack,
    SourcesPack, SubAgentsPack, ToolPack, WebPack, offer_skill_search,
};
pub use self::plan::{PlanBoard, TodoItem, TodoStatus};
pub use self::policy::{
    CallFacts, Permission, PermissionGate, PermissionMode, PermissionRequest, PermissionRule,
    Policy, ToolClass, Verdict, conflicts_with_rules, generalize_call, glob_matches, rule_key,
};
pub use self::process::kill_process_tree;
pub use self::redact::redact_secrets;
pub use self::registry::{ParsedCall, ToolCalling, ToolRegistry, ToolSpec, compose_system_prompt};
pub use self::reply::{FinishReason, ModelReply, NativeCall, Reasoning, RetryNotice};
pub use self::signal::{
    Repair, TurnSignal, UNKNOWN_TOOL, WEIGHT_DENIAL, WEIGHT_FAILURE, WEIGHT_REPAIR, WEIGHT_REPEAT,
    probe_name,
};
pub use self::skills::{
    NoteSkill, Skill, SkillCatalogue, SkillFileError, SkillIndex, SkillLocation, SkillRoots,
    SkillSource,
};
pub use self::source::{
    Disclosure, Generation, Installed, LoadedTools, MAX_SOURCE_RESULT_BYTES, Refresh, SourceCall,
    SourceError, SourceGate, SourceRegistry, SourceRegistryError, SourceTool, ToolSource,
    UNTRUSTED_RESULTS_NOTE,
};
pub use self::subagent::{SubAgents, run_sub_agent};
pub use self::summarize::{MAX_SUMMARY_PARTS, SideModel, SideModelError, WholeText};
pub use self::tool::{
    AgentTool, ArgumentError, DocumentError, Extensions, FileTools, MissingCapability,
    SkillDocuments, ToolContext, ToolEffect, ToolOutcome, ToolOutput, Typed, TypedTool, schema_for,
};
pub use self::tools::CommandRequest;
pub use self::turn::{
    CUT_OFF_NOTE, CompactReason, Compacted, ContinueNudge, ModelProfile, NoSink, REPLY_ENDED_NOTE,
    ReplySink, ResultFilter, StructuredEnd, TurnEnd, TurnEvent, TurnHost, TurnOptions,
    announces_more_work, run_structured_turn, run_turn,
};
pub use self::usage::{
    TokenUsage, UsageReport, UsageTally, estimate_tokens, needs_compaction_by_tokens,
};
pub use self::web::{
    MAX_PAGE_TEXT_BYTES, MAX_SEARCH_RESULTS, SearchHit, WebAccess, WebError, WebFetch, WebPage,
    WebSearch, WebSearchTool, url_problem,
};
pub use images::{ImageDescriber, described_image, image_media_type};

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
