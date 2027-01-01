//! One agent session (task 0381): what the chat and the terminal assistant share around a turn.
//!
//! Both build the same registry (the read-only tools, `read_file`'s document description, the MCP
//! tools the person turned on, `web_fetch` only when allowed), look up the folder's skills and
//! `AGENTS.md`/`CLAUDE.md` instructions, choose how the model calls tools, compose the system
//! prompt, and assemble the same [`ToolContext`] (sandboxed folder, notes, skill documents, side
//! model calls, web reader, file changes behind approvals, source gate). The hosts keep only what
//! differs: their interrupts, their intro text, their conversation storage ([`TurnHost`]) and how
//! they show events.

use std::path::Path;
use std::sync::Arc;

use fm_vfs::ProviderRegistry;
use sendril_agent::checkpoint::CheckpointLog;
use sendril_agent::custom::canonical_tool;
use sendril_agent::{
    CommandRunner, CompletePack, DisclosedSourcesPack, Disclosure, ExecPack, FileChanges,
    FileChangesPack, FilesPack, ModelProfile, NoteProposal, NotesAccess, NotesPack, PackPolicy,
    PlanBoard, PlanPack, Policy, RunCodePack, SkillCatalogue, SkillIndex, SkillsPack,
    SourceRegistry, SubAgentsPack, ToolCalling, ToolContext, ToolPack, ToolRegistry, ToolSpec,
    TurnEnd, TurnEvent, TurnHost, TurnOptions, WebAccess, WebPack, compose_system_prompt,
    offer_skill_search, redact_secrets, run_turn,
};
use tokio_util::sync::CancellationToken;

use super::{
    ApprovalBroker, ApprovalOwner, Approver, ChangeScope, ConversationLedger, FolderChanges,
    FolderTools, GrantAccess, ModelSideCalls, NamedHost, PermissionApprovals, ProcessRunner,
    ProcessTable, ProjectContext, READ_FILE_DESCRIPTION, SkillFolderDocuments, SkillScope,
    SourceApprovals, ToolHost, WebReader, project_context, site_of_folder, tool_calling,
};
use crate::agent::chat_generator::ChatGenerator;
use crate::agent::friction::{FrictionStats, UNKNOWN_PROFILE};
use crate::agent::llm_profiles::LlmRole;

/// The answer a host gives when the model kept calling tools until the step limit.
pub(crate) const STEP_LIMIT_ANSWER: &str = "I stopped after many steps. Ask again to continue.";

/// What the model is told when it may run commands itself (task 0392).
const EXEC_NOTE: &str = "\n\nYou can run commands in the working folder with exec when you need \
     their result: builds, tests, linters, scripts. Give each a plain explanation; the person may \
     be asked to approve it. Use the file tools rather than commands to list, read or search \
     files. For something that keeps running (a server, a watcher) set background, read it with \
     process_output and stop it with process_stop when done. Where the system has one, commands \
     run in a sandbox: they write only in the working folder and the temp folder, cannot read \
     credential folders and have no network. If a command is refused something it must do, call \
     exec again with `network` or `unsandboxed` and say why in the explanation.";

/// What an agent session needs from the application, shared by every request.
#[derive(Clone, Copy)]
pub(crate) struct AgentTooling<'a> {
    /// The providers the folder is opened through.
    pub(crate) providers: &'a ProviderRegistry,
    /// The notes folder, when one is set.
    pub(crate) notes: Option<&'a dyn NotesAccess>,
    /// The skill headers remembered between requests.
    pub(crate) skills: &'a Arc<SkillIndex>,
    /// The file changes waiting for the person's answer (task 0371).
    pub(crate) approvals: &'a ApprovalBroker,
    /// The tools of the running MCP servers (task 0370).
    pub(crate) sources: &'a SourceRegistry,
    /// The background processes the assistants started (task 0392).
    pub(crate) processes: &'a ProcessTable,
    /// What each conversation and session remembers between requests (task 0401).
    pub(crate) ledger: &'a ConversationLedger,
    /// Capabilities beyond the built-in ones, for tools that read them from the context (task
    /// 0384).
    pub(crate) extensions: Option<&'a sendril_agent::Extensions>,
    /// Where the signals of each turn are counted (task 0408); `None` when the person turned the
    /// statistics off.
    pub(crate) friction: Option<&'a FrictionStats>,
    /// Where rules proposed from repeated approvals are counted and accepted (task 0409); `None`
    /// when a host does not offer them.
    pub(crate) learned: Option<crate::agent::learned_rules::LearningTooling<'a>>,
    /// The lessons the assistants learn and are given as hints (task 0410); `None` when the
    /// person turned them off or a host does not offer them.
    pub(crate) lessons: Option<&'a Arc<crate::agent::lessons::Lessons>>,
}

/// Where and how one session works.
pub(crate) struct SessionSetup<'a> {
    /// The folder the tools read, as a location URL.
    pub(crate) folder: &'a str,
    /// The question the folder's note skills are matched against.
    pub(crate) question: &'a str,
    /// Which skill folders may be read.
    pub(crate) skill_scope: SkillScope,
    /// Whether `web_fetch` may read web pages (task 0363); off, the model is not told about it.
    pub(crate) allow_web: bool,
    /// Whether the model may run commands itself (`exec`, task 0392); off, it is not told about it.
    pub(crate) allow_commands: bool,
    /// Whether the model may write scripts that call the read-only tools (`run_code`, task 0469).
    /// `PROCYON_RUN_CODE` overrides it in both directions for one run (`1`/`on` on, `0`/`off` off),
    /// for headless runs and benchmarks that have no settings page.
    pub(crate) run_code: bool,
    /// The SearXNG instance for `web_search` (task 0472); `PROCYON_SEARXNG_URL` is the fallback.
    pub(crate) web_search_url: &'a str,
    /// Source tools above which they are hidden behind `tool_search` (task 0470); 0 never hides.
    /// `PROCYON_TOOL_SEARCH_THRESHOLD` overrides it for one run.
    pub(crate) tool_search_threshold: u32,
    /// Whether the model is told about the file-changing tools (they stay understood either way).
    pub(crate) allow_file_changes: bool,
    /// Whether plan mode is on: the model ends it with `exit_plan_mode` (task 0396).
    pub(crate) plan_mode: bool,
    /// The conversation or session whose todo list and plan this is.
    pub(crate) board_key: &'a str,
}

/// The per-request part of a turn: who asks, what they allowed, and how they stop it.
pub(crate) struct RunScope<'a> {
    /// The folder new files go in when it is not the tools folder (a terminal inside its root).
    pub(crate) working_directory: Option<&'a str>,
    /// The person's question, for the approvals of file changes.
    pub(crate) question: &'a str,
    /// Whether the model may create and edit files, each after approval (task 0371).
    pub(crate) allow_file_writes: bool,
    /// What may run without asking (task 0391).
    pub(crate) policy: Policy,
    /// Local hosts the person named in messages they typed, which `web_fetch` may read (0365).
    pub(crate) named_hosts: Vec<NamedHost>,
    /// The request, which owns the approvals it waits for.
    pub(crate) owner: &'a ApprovalOwner,
    /// The conversation or terminal session, which owns the background processes (task 0392).
    pub(crate) process_owner: &'a str,
    /// What the person allowed for the conversation or session.
    pub(crate) grants: &'a dyn GrantAccess,
    /// Stops side model calls.
    pub(crate) cancellation: CancellationToken,
    /// Whether the person stopped the turn, for hosts that track it outside the token.
    pub(crate) stopped: Option<Box<dyn Fn() -> bool + Send + Sync + 'a>>,
}

/// One session: its registry, its folder, its project context and how its model calls tools.
pub(crate) struct AgentSession<'t, I> {
    tooling: AgentTooling<'t>,
    registry: ToolRegistry<I>,
    files: FolderTools,
    folder: String,
    project: ProjectContext,
    calling: ToolCalling,
    profile: ModelProfile,
    /// The model the turns run on, which their statistics are kept by.
    model_label: String,
    allow_web: bool,
    search: Option<super::web_search::Searxng>,
    allow_commands: bool,
    board: Arc<PlanBoard>,
    checkpoints: Arc<CheckpointLog>,
    /// Names the checkpoints on disk.
    board_key: String,
    /// The conversation's size as the provider last counted it (task 0398).
    prompt_tokens: Arc<std::sync::atomic::AtomicU64>,
    source_tools: usize,
    source_notes: Vec<String>,
    /// Model calls a turn may make; the loop's default when `None`.
    max_steps: Option<usize>,
}

impl<'t, I: From<NoteProposal> + Send + 'static> AgentSession<'t, I> {
    /// Opens a session whose registry is the standard tool packs (files with `read_file`'s
    /// document description, notes, skills, `web_fetch` and `exec` when allowed, the file changes,
    /// the MCP and plugin tools) plus the host's own `extra` packs, then reads the folder's skills
    /// and instructions.
    pub(crate) async fn open(
        generator: &impl ChatGenerator,
        tooling: AgentTooling<'t>,
        extra: &[&dyn ToolPack<I>],
        setup: SessionSetup<'_>,
    ) -> Self {
        let files = FilesPack::default().describing_read_file(READ_FILE_DESCRIPTION);
        let sources = DisclosedSourcesPack {
            sources: tooling.sources,
            disclosure: Disclosure {
                threshold: tool_search_threshold(
                    setup.tool_search_threshold,
                    std::env::var("PROCYON_TOOL_SEARCH_THRESHOLD").ok(),
                ),
                loaded: tooling.ledger.loaded_tools(setup.board_key),
            },
        };
        let mut packs: Vec<&dyn ToolPack<I>> = vec![
            &files,
            &NotesPack,
            &SkillsPack,
            &WebPack,
            &FileChangesPack,
            &ExecPack,
            &SubAgentsPack,
            &PlanPack,
            &CompletePack,
        ];
        packs.extend_from_slice(extra);
        packs.push(&sources);
        // Last: the script may call every read-only tool installed before it.
        packs.push(&RunCodePack);
        let policy = PackPolicy {
            web: setup.allow_web,
            file_changes: setup.allow_file_changes,
            exec: setup.allow_commands,
            sub_agents: true,
            plan_mode: setup.plan_mode,
            // Off until the friction statistics (nudges and what followed) show it helps.
            complete_tool: false,
            // Off unless the person turned it on; `PROCYON_RUN_CODE` overrides either way.
            run_code: run_code_enabled(setup.run_code, std::env::var("PROCYON_RUN_CODE").ok()),
        };
        let (mut registry, installed) = ToolRegistry::from_packs(&packs, &policy);
        // Searching needs a provider; without one the model is not told about the tool.
        let search = super::web_search::Searxng::new(setup.web_search_url)
            .or_else(super::web_search::Searxng::from_env);
        registry.set_hidden("web_search", search.is_none());
        let files = FolderTools::open(tooling.providers, setup.folder);
        let project = project_context(
            tooling.skills,
            tooling.providers,
            tooling.notes,
            setup.folder,
            setup.question,
            setup.skill_scope,
        )
        .await;
        offer_skill_search(&mut registry, &project.skills);
        registry.set_dialect(
            generator
                .tool_dialect(crate::agent::llm_profiles::LlmRole::Chat)
                .await,
        );
        let (calling, profile) = tool_calling(generator).await;
        // An image reaches the model only in a native tool message; the text protocol has none.
        let vision = calling == ToolCalling::Native
            && generator
                .accepts_images(crate::agent::llm_profiles::LlmRole::Chat)
                .await
                .unwrap_or(false);
        let files = files.with_vision(vision);
        let mut session = Self {
            tooling,
            registry,
            files,
            folder: setup.folder.to_owned(),
            project,
            calling,
            profile,
            model_label: generator
                .model_label(LlmRole::Chat)
                .await
                .unwrap_or_else(|| UNKNOWN_PROFILE.to_owned()),
            allow_web: setup.allow_web,
            search,
            allow_commands: setup.allow_commands,
            board: tooling.ledger.plan_board(setup.board_key),
            checkpoints: tooling.ledger.checkpoint_log(setup.board_key),
            board_key: setup.board_key.to_owned(),
            prompt_tokens: tooling.ledger.prompt_tokens(setup.board_key),
            source_tools: installed.tools,
            source_notes: installed.notes,
            max_steps: None,
        };
        // An agent invoked before the session was made (a chat) limits this turn (task 0400).
        if let Some(allowed) = tooling.ledger.take_tool_limit(setup.board_key) {
            session.limit_tools(&allowed);
        }
        session
    }

    /// Limits the session to the tools named (case-insensitively), for an invoked agent (task
    /// 0400). The session is made for one request, so the limit lasts as long as it does.
    pub(crate) fn limit_tools(&mut self, allowed: &[String]) {
        let drop: Vec<String> = self
            .registry
            .names()
            .filter(|name| {
                !allowed
                    .iter()
                    .any(|tool| canonical_tool(tool).eq_ignore_ascii_case(name))
            })
            .map(str::to_owned)
            .collect();
        for name in drop {
            self.registry.remove(&name);
        }
        // Without the tool that loads them, the prompt and the hint would name skills in vain.
        if !self.registry.contains("read_skill") {
            self.project.skills = SkillCatalogue::default();
        }
    }

    /// Bounds the model calls of every turn of this session (task 0413).
    pub(crate) fn limit_steps(&mut self, steps: usize) {
        self.max_steps = Some(steps);
    }

    /// How the model calls tools.
    pub(crate) fn calling(&self) -> ToolCalling {
        self.calling
    }

    /// The sandboxed folder, for hosts that read attachments before the turn.
    pub(crate) fn files(&self) -> &FolderTools {
        &self.files
    }

    /// The names the model is told.
    pub(crate) fn dialect(&self) -> sendril_agent::Dialect {
        self.registry.dialect().clone()
    }

    /// The tool specs for a native endpoint (empty for the text protocol).
    pub(crate) fn tool_specs(&self) -> Vec<ToolSpec> {
        self.registry.specs_for(self.calling)
    }

    /// What the tool sources reported while installing (an out-of-date list, a source gone), for
    /// the host to show as steps. Taken once.
    pub(crate) fn take_source_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.source_notes)
    }

    /// The system prompt: the host's `intro`, the folder's instructions, the untrusted-results
    /// note when MCP tools are installed, the model's dialect notes, then the tools and skills.
    pub(crate) fn system_prompt(&self, intro: &str) -> String {
        let mut base = intro.to_owned();
        if !self.project.instructions.is_empty() {
            base.push_str("\n\n");
            base.push_str(&self.project.instructions);
        }
        if self.source_tools > 0 {
            base.push_str("\n\n");
            base.push_str(sendril_agent::UNTRUSTED_RESULTS_NOTE);
        }
        if self.allow_commands {
            base.push_str(EXEC_NOTE);
        }
        // The plan and the todo list live here, not in the conversation, so compaction of the
        // conversation cannot lose them.
        let board = self.board.prompt_section();
        if !board.is_empty() {
            base.push_str("\n\n");
            base.push_str(&board);
        }
        self.profile.append_prompt_notes(&mut base);
        compose_system_prompt(&base, &self.registry, self.calling, &self.project.skills)
    }

    /// Runs one turn on `host` with the session's tools, secret redaction of every result, and the
    /// capabilities `scope` allows.
    pub(crate) async fn run<G, H>(
        &self,
        generator: &G,
        host: &mut H,
        scope: RunScope<'_>,
        on_event: &mut (dyn FnMut(TurnEvent) + Send),
    ) -> Result<TurnEnd<I>, H::Error>
    where
        G: ChatGenerator,
        H: TurnHost,
    {
        let providers = self.tooling.providers;
        let skill_documents = SkillFolderDocuments::new(providers);
        let stopped: Option<Arc<dyn Fn() -> bool + Send + Sync + '_>> =
            scope.stopped.map(Arc::from);
        let mut side_calls = ModelSideCalls::new(generator, scope.cancellation.clone()).await;
        if let Some(stopped) = stopped.clone() {
            side_calls = side_calls.stopped_when(move || stopped());
        }
        let web = WebReader::new(providers).allowing(scope.named_hosts);
        // Commands run in the folder on this computer, and are judged against it (task 0429).
        let site = site_of_folder(self.files.host().and_then(ToolHost::local_root));
        let learning = self.tooling.learned.map(|tooling| {
            crate::agent::learned_rules::Learning::new(
                tooling,
                scope.policy.rules.clone(),
                site.clone(),
            )
        });
        let approver = Approver::new(self.tooling.approvals, scope.owner, site).learning(learning);
        let changes = FolderChanges::new(ChangeScope {
            providers,
            host: self.files.host(),
            working_directory: scope.working_directory,
            tools_folder: &self.folder,
            question: scope.question,
            grants: scope.grants,
            approver: &approver,
        });
        let source_approvals = SourceApprovals {
            approver: &approver,
            grants: scope.grants,
        };
        let permission_approvals = PermissionApprovals {
            approver: &approver,
            grants: scope.grants,
        };
        let sub_agents = super::sub_agents::SessionSubAgents {
            generator,
            calling: self.calling,
            profile: self.profile,
            allow_web: self.allow_web,
            dialect: self.dialect(),
            cancellation: scope.cancellation.clone(),
            stopped: stopped.clone(),
        };
        let command_root = self
            .files
            .host()
            .and_then(ToolHost::local_root)
            .map(Path::to_path_buf);
        let sandbox = command_root
            .as_deref()
            .and_then(super::exec::default_sandbox_profile);
        let files = super::describe::SeeingFiles {
            folder: &self.files,
            generator,
            cancellation: scope.cancellation.clone(),
        };
        let commands = ProcessRunner::new(
            self.tooling.processes,
            scope.process_owner,
            command_root,
            scope.cancellation,
            stopped,
        )
        .sandboxed(sandbox);
        let ctx = ToolContext {
            sub_agents: Some(&sub_agents),
            plan: Some(&self.board),
            notes: self.tooling.notes,
            files: Some(&files),
            source_gate: Some(&source_approvals),
            permission_gate: Some(&permission_approvals),
            changes: scope
                .allow_file_writes
                .then_some(&changes as &dyn FileChanges),
            documents: Some(&skill_documents),
            side_model: Some(&side_calls),
            web: self.allow_web.then_some(&web as &dyn WebAccess),
            web_search: self
                .allow_web
                .then_some(
                    self.search
                        .as_ref()
                        .map(|engine| engine as &dyn sendril_agent::WebSearch),
                )
                .flatten(),
            commands: self
                .allow_commands
                .then_some(&commands as &dyn CommandRunner),
            extensions: self.tooling.extensions,
            ..ToolContext::new(&self.project.skills)
        };
        // A skill the person named has files the model may then read, also a slash-only one.
        if let Some(named) = scope.question.trim().strip_prefix('/') {
            let name = named.split_whitespace().next().unwrap_or_default();
            self.project.skills.invoke(name);
        }
        // The skills this request matches go after the history, where a changed line does not
        // change what the model server has read of the prompt before it (task 0465).
        if let Some(hint) = self.project.skills.ranked_hint(scope.question) {
            host.push_note(&hint);
        }
        self.board.begin_turn();
        self.tooling.processes.begin_turn(scope.process_owner);
        // What the turn changes is kept, so the person can undo it (task 0397).
        self.checkpoints.begin_turn(scope.question);
        let log = &self.checkpoints;
        let prompt_tokens = &self.prompt_tokens;
        // Content-free signals of the turn, counted once it ends, whatever way it ends (task 0408).
        let mut signals = Vec::new();
        // The finished calls, for the lessons learned from a failure that was then fixed (0410).
        let mut calls = Vec::new();
        let lessons = self.tooling.lessons;
        let on_event = &mut |event: TurnEvent| {
            match &event {
                TurnEvent::FileChanged(change) => log.record(change),
                TurnEvent::Call(report) => {
                    signals.extend(sendril_agent::TurnSignal::of_call(report));
                    if lessons.is_some() {
                        calls.push(crate::agent::lessons::recovery_input(report));
                    }
                }
                TurnEvent::Nudge { kind, followed } => signals.push(if *followed {
                    sendril_agent::TurnSignal::NudgeFollowed { kind }
                } else {
                    sendril_agent::TurnSignal::Nudged { kind }
                }),
                // Only a count the provider reported says how full the window is.
                TurnEvent::Usage(report) if !report.estimated => {
                    prompt_tokens.store(report.call.input, std::sync::atomic::Ordering::Relaxed)
                }
                _ => {}
            }
            on_event(event);
        };
        // The hint hook of the lessons, given the tools this session really has.
        let turn_lessons = match lessons {
            Some(lessons) => {
                lessons
                    .begin_turn(self.registry.names().map(str::to_owned).collect())
                    .await
            }
            None => None,
        };
        let mut hooks = self.tooling.sources.hooks();
        hooks.extend(turn_lessons.as_ref().map(|turn| turn.hook()));
        let options = TurnOptions {
            profile: self.profile,
            filter_result: Some(sendril_agent::ResultFilter::new(redact_secrets)),
            policy: Some(scope.policy),
            hooks,
            prompt: Some(scope.question.to_owned()),
            // An approved plan ends plan mode: the rest of the turn asks, as in the default mode.
            after_plan_mode: Some(sendril_agent::PermissionMode::Ask),
            max_steps: self.max_steps.unwrap_or(TurnOptions::default().max_steps),
            context_window: generator.context_window(LlmRole::Chat).await.map(u64::from),
            ..TurnOptions::default()
        };
        let end = run_turn(host, &self.registry, &ctx, &options, on_event).await;
        if let Ok(end) = &end {
            signals.push(sendril_agent::TurnSignal::TurnEnd { kind: end.kind() });
        }
        if let Some(friction) = self.tooling.friction {
            friction.record_turn(&self.model_label, &signals);
        }
        // Scoring the hints and learning from recoveries follow in the background (task 0410).
        if let Some(lessons) = lessons {
            lessons.after_turn(turn_lessons, &calls, signals);
        }
        self.tooling
            .ledger
            .save_checkpoints(&self.board_key, &self.checkpoints);
        self.tooling.ledger.save_loaded_tools(&self.board_key);
        end
    }
}

/// The tool-search threshold of this run: the setting, unless `PROCYON_TOOL_SEARCH_THRESHOLD`
/// holds a number.
fn tool_search_threshold(setting: u32, environment: Option<String>) -> usize {
    environment
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(setting as usize)
}

/// Whether `run_code` (task 0469) is on for this run: the setting, unless `PROCYON_RUN_CODE` says
/// `1`/`true`/`on` or `0`/`false`/`off`. Any other value, or none, leaves the setting in charge, so
/// the environment can switch the tool off as well as on.
fn run_code_enabled(setting: bool, environment: Option<String>) -> bool {
    match environment.as_deref().map(str::trim) {
        Some("1" | "true" | "on") => true,
        Some("0" | "false" | "off") => false,
        _ => setting,
    }
}

#[cfg(test)]
mod run_code_switch_tests {
    use super::{run_code_enabled, tool_search_threshold};

    #[test]
    fn the_environment_overrides_the_tool_search_setting_only_with_a_number() {
        assert_eq!(tool_search_threshold(40, None), 40);
        assert_eq!(tool_search_threshold(40, Some(" 7 ".into())), 7);
        assert_eq!(tool_search_threshold(40, Some("0".into())), 0);
        assert_eq!(tool_search_threshold(40, Some("many".into())), 40);
    }

    #[test]
    fn the_environment_overrides_the_setting_both_ways_and_only_when_it_says_so() {
        let var = |value: &str| Some(value.to_owned());
        assert!(run_code_enabled(false, var("1")));
        assert!(!run_code_enabled(true, var("off")));
        assert!(run_code_enabled(true, None));
        assert!(!run_code_enabled(false, var("maybe")));
        assert!(run_code_enabled(true, var("")));
    }
}
