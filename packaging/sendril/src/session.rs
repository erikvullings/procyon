//! One run: the tools, the permission policy, the prompt, the turn loop and its report.

use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sendril_agent::command_effects::CommandSite;
use sendril_agent::instructions::{
    MAX_INSTRUCTION_BYTES, instruction_candidates, instructions_section, read_instructions,
};
use sendril_agent::os_sandbox::{self, Mechanism};
use sendril_agent::store::StoreHandle;
use sendril_agent::trajectory::{AgentInfo, TrajectoryEnd, TrajectoryRecorder};
use sendril_agent::{
    ExecPack, FileChangesPack, FilesPack, PackPolicy, PermissionMode, Policy, ResultFilter,
    SkillIndex, SkillRoots, SkillsPack, ToolCalling, ToolContext, ToolPack, ToolRegistry, TurnEnd,
    TurnEvent, TurnOptions, UsageTally, compose_system_prompt, redact_secrets, run_turn,
};
use sendril_llm::{LlmProbeRequest, LlmProbeTransport};
use tokio_util::sync::CancellationToken;

use crate::approval::{ApprovalGate, Approver};
use crate::changes::LocalChanges;
use crate::commands::{LocalCommands, Sandbox};
use crate::error::{CliError, Exit};
use crate::files::LocalFiles;
use crate::model::{EndpointHost, ModelError, Notices, Room, Setup};
use crate::report::{RunOutcome, RunReport, Usage};
use crate::window::context_window;
use crate::workspace::Workspace;

/// What the person asked for, apart from the model.
#[derive(Debug, Clone)]
pub struct RunOptions {
    /// The folder the agent works in.
    pub workspace: PathBuf,
    /// Offer the tools that change files.
    pub allow_edits: bool,
    /// Offer the tools that run commands.
    pub allow_exec: bool,
    /// Run commands as the person, outside the operating-system sandbox.
    pub unsandboxed: bool,
    /// The sandbox mechanism to use instead of the one this computer offers (for tests).
    pub mechanism: Option<Mechanism>,
    /// Answer every approval with yes.
    pub auto_approve: bool,
    /// Most model calls with tool calls; `None` is no limit.
    pub max_steps: Option<usize>,
    /// Longest the whole run may take; `None` is no limit.
    pub timeout: Option<Duration>,
    /// The model's context window in tokens when the person gave one; `None` asks the endpoint.
    pub context_window: Option<u64>,
}

/// Where the run shows what it does.
pub trait Console: Send + Sync {
    /// A finished line of the answer.
    fn answer(&self, line: &str);
    /// A step, a warning, a count: not part of the answer.
    fn info(&self, text: &str);
}

/// What the run is connected to.
pub struct Services<T: LlmProbeTransport> {
    /// Sends the model requests.
    pub transport: T,
    /// The endpoint and model.
    pub request: LlmProbeRequest,
    /// How the endpoint calls tools.
    pub calling: ToolCalling,
    /// Answers questions.
    pub approver: Arc<dyn Approver>,
    /// Shows progress.
    pub console: Arc<dyn Console>,
    /// The person's home folder, for user-level skills; `None` leaves them out.
    pub home: Option<PathBuf>,
}

/// Retry notices as lines of progress.
struct ConsoleNotices(Arc<dyn Console>);

impl Notices for ConsoleNotices {
    fn retrying(&self, notice: &sendril_agent::RetryNotice) {
        self.0.info(&format!(
            "model call failed ({}); asking again in {} s",
            notice.reason,
            notice.wait.as_secs().max(1)
        ));
    }

    fn compacted(&self, before: usize, after: usize) {
        self.0
            .info(&format!("compacted history: {before} -> {after} messages"));
    }

    fn compaction_failed(&self, reason: &str) {
        self.0.info(&format!(
            "could not summarise the earlier steps ({reason}); the oldest are left out instead"
        ));
    }
}

/// The base of the system prompt.
const INTRO: &str = "You are a coding agent working in a folder on the person's computer, for a \
     task they gave you in one message. Nobody can answer questions while you work, so decide for \
     yourself and finish the task. Paths are relative to the folder and cannot leave it. Use the \
     tools to look at files; make the call in the same reply rather than saying you will. When \
     the task is done, reply with a short plain-text summary of what you found or did.";

/// What the model is told about what it may change and run.
fn capabilities(options: &RunOptions) -> String {
    let edits = if options.allow_edits {
        " You can create files with write_file (subfolders allowed) and change existing files \
         with edit_file, multi_edit or apply_patch. If a change is declined, stop and say so."
    } else {
        " You cannot change files."
    };
    let exec = if options.allow_exec {
        " You can run commands with exec (builds, tests, scripts); check your work with them when \
         you can."
    } else {
        " You cannot run commands."
    };
    format!("{edits}{exec}")
}

/// The policy a run's flags stand for: read-only unless something is allowed; with
/// `--auto-approve` the allowed things run unasked.
pub fn policy_for(options: &RunOptions) -> Policy {
    Policy::with_mode(if !options.allow_edits && !options.allow_exec {
        PermissionMode::Plan
    } else if options.auto_approve {
        PermissionMode::Auto
    } else {
        PermissionMode::Ask
    })
}

/// The registry of a run: files and skills always, changes and commands as allowed.
fn registry_for(options: &RunOptions) -> ToolRegistry<Infallible> {
    let policy = PackPolicy {
        file_changes: options.allow_edits,
        exec: options.allow_exec,
        ..PackPolicy::default()
    };
    let packs: [&dyn ToolPack<Infallible>; 4] = [
        &FilesPack::default(),
        &SkillsPack,
        &FileChangesPack,
        &ExecPack,
    ];
    let (mut registry, _) = ToolRegistry::from_packs(&packs, &policy);
    // There is no side model here to summarise with.
    registry.set_hidden("summarize_file", true);
    registry
}

/// The folders whose instruction files apply, outermost first: the workspace and the folders
/// above it up to the repository root (or, without one, the home folder).
fn instruction_folders(root: &Path, home: Option<&Path>) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    for folder in root.ancestors() {
        if Some(folder) == home {
            break;
        }
        folders.push(folder.to_path_buf());
        if folder.join(".git").exists() {
            break;
        }
    }
    folders.reverse();
    folders
}

/// The `AGENTS.md` and `CLAUDE.md` text that applies to the workspace, as a prompt section.
async fn instructions_for(store: &StoreHandle, root: &Path, home: Option<&Path>) -> String {
    let folders: Vec<String> = instruction_folders(root, home)
        .iter()
        .map(|folder| folder.to_string_lossy().into_owned())
        .collect();
    let candidates = instruction_candidates(store, &folders, |folder, name| {
        match Path::new(folder).strip_prefix(root) {
            Ok(inside) => {
                let relative = inside.join(name).to_string_lossy().replace('\\', "/");
                (relative.clone(), Some(relative))
            }
            Err(_) => (format!("{folder}/{name} (above the working folder)"), None),
        }
    });
    instructions_section(&read_instructions(&candidates, MAX_INSTRUCTION_BYTES).await)
}

/// A name for the run in its trajectory.
fn session_id() -> String {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis());
    format!("sendril-{millis}-{}", std::process::id())
}

/// How a turn that did not answer is told to the person.
fn unfinished(end: &TurnEnd<Infallible>, timed_out: bool, limit: Option<Duration>) -> String {
    match end {
        TurnEnd::Cancelled if timed_out => format!(
            "stopped after the {}-second limit",
            limit.map_or(0, |limit| limit.as_secs())
        ),
        TurnEnd::Cancelled => "the run was stopped".to_owned(),
        TurnEnd::StepLimit => "stopped at the step limit".to_owned(),
        TurnEnd::LoopStopped(note) => note.clone(),
        TurnEnd::EmptyReply => "the model returned no text".to_owned(),
        TurnEnd::CutOff => "the model's reply was cut off at its output limit".to_owned(),
        _ => "the turn ended in a way this program does not know".to_owned(),
    }
}

/// The sandbox the commands of a run use: none when commands are not offered or the person asked
/// for `--unsandboxed`; otherwise the mechanism of this computer, and a refusal when it has none.
fn sandbox_for(
    options: &RunOptions,
    workspace: &Workspace,
    home: Option<&Path>,
) -> Result<Option<Sandbox>, CliError> {
    if !options.allow_exec || options.unsandboxed {
        return Ok(None);
    }
    let mechanism = options
        .mechanism
        .clone()
        .unwrap_or_else(|| os_sandbox::mechanism().clone());
    Sandbox::for_workspace(workspace, &std::env::temp_dir(), home, mechanism)
        .map(Some)
        .map_err(|reason| CliError::NoSandbox { reason })
}

/// Runs `task` once.
pub async fn run<T: LlmProbeTransport>(
    options: &RunOptions,
    services: Services<T>,
    task: &str,
    model_name: &str,
) -> Result<RunOutcome, CliError> {
    if task.trim().is_empty() {
        return Err(CliError::EmptyTask);
    }
    let workspace = Workspace::open(&options.workspace).map_err(|error| CliError::Workspace {
        path: options.workspace.clone(),
        reason: error.to_string(),
    })?;
    let Services {
        transport,
        request,
        calling,
        approver,
        console,
        home,
    } = services;
    let sandbox = sandbox_for(options, &workspace, home.as_deref())?;
    if options.allow_exec {
        console.info(&match &sandbox {
            Some(sandbox) => sandbox.describe(),
            None => "warning: commands run on this machine with your rights, outside any sandbox \
                     (--unsandboxed)"
                .to_owned(),
        });
    }

    let store = StoreHandle::local();
    let roots = SkillRoots::standard(Some(workspace.root()), home.as_deref(), &[]);
    let skills = SkillIndex::new().discover(&store, &roots).await;
    let registry = registry_for(options);
    let mut system_prompt = compose_system_prompt(
        &format!("{INTRO}{}", capabilities(options)),
        &registry,
        calling,
        &skills,
    );
    let instructions = instructions_for(&store, workspace.root(), home.as_deref()).await;
    if !instructions.is_empty() {
        system_prompt.push_str("\n\n");
        system_prompt.push_str(&instructions);
    }

    let cancellation = CancellationToken::new();
    let timed_out = Arc::new(AtomicBool::new(false));
    let timer = options.timeout.map(|limit| {
        let (flag, token) = (Arc::clone(&timed_out), cancellation.clone());
        tokio::spawn(async move {
            tokio::time::sleep(limit).await;
            flag.store(true, Ordering::SeqCst);
            token.cancel();
        })
    });
    let interrupt = {
        let token = cancellation.clone();
        tokio::spawn(async move {
            if tokio::signal::ctrl_c().await.is_ok() {
                token.cancel();
            }
        })
    };

    let window = context_window(options.context_window, &transport, &request, &cancellation).await;
    console.info(&window.describe());
    let tools = registry.specs_for(calling);
    let fixed_bytes = system_prompt.len()
        + tools
            .iter()
            .map(|tool| tool.name.len() + tool.description.len() + tool.schema.to_string().len())
            .sum::<usize>();
    let mut host = EndpointHost::new(
        transport,
        request,
        Setup {
            system_prompt,
            tools,
            calling,
            room: Some(Room {
                conversation_bytes: window.conversation_budget(fixed_bytes),
                side_input_bytes: window.side_input_bytes(),
            }),
        },
        task,
        cancellation.clone(),
        Arc::new(ConsoleNotices(Arc::clone(&console))),
    );

    let files = LocalFiles::new(workspace.clone());
    let changes = LocalChanges::new(workspace.clone(), Arc::clone(&approver));
    let site = CommandSite {
        cwd: Some(workspace.root().to_string_lossy().into_owned()),
        home: home
            .as_ref()
            .map(|home| home.to_string_lossy().into_owned()),
    };
    let commands = LocalCommands::new(
        workspace.clone(),
        Arc::clone(&approver),
        site.clone(),
        sandbox,
    );
    let gate = ApprovalGate::new(Arc::clone(&approver), site);
    let ctx = ToolContext {
        files: Some(&files),
        changes: options
            .allow_edits
            .then_some(&changes as &dyn sendril_agent::FileChanges),
        commands: options
            .allow_exec
            .then_some(&commands as &dyn sendril_agent::CommandRunner),
        permission_gate: Some(&gate),
        ..ToolContext::new(&skills)
    };
    let turn = TurnOptions {
        max_steps: options.max_steps.unwrap_or(usize::MAX),
        policy: Some(policy_for(options)),
        prompt: Some(task.to_owned()),
        context_window: Some(window.tokens),
        filter_result: Some(ResultFilter::new(redact_secrets)),
        ..TurnOptions::default()
    };

    let started = Instant::now();
    let mut recorder = TrajectoryRecorder::new(
        session_id(),
        AgentInfo {
            name: "sendril".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            model_name: Some(model_name.to_owned()),
        },
    );
    recorder.user_message(task);
    let mut steps = Vec::new();
    let mut changed = Vec::new();
    let mut tally = UsageTally::default();
    let mut compactions = 0_usize;
    let result = run_turn(&mut host, &registry, &ctx, &turn, &mut |event| {
        recorder.observe(&event);
        match event {
            TurnEvent::Line(line) => console.answer(&line),
            TurnEvent::Step(text)
            | TurnEvent::LoopStopped(text)
            | TurnEvent::SourceNote(text)
            | TurnEvent::Hook(text) => {
                console.info(&text);
                steps.push(text);
            }
            TurnEvent::FileChanged(change) => changed.push(change.path),
            TurnEvent::Compacted { before, after } => {
                compactions += 1;
                steps.push(format!(
                    "Compacted the history: about {before} tokens became about {after}"
                ));
            }
            TurnEvent::Usage(report) => tally.add(&report),
            _ => {}
        }
    })
    .await;
    if let Some(timer) = timer {
        timer.abort();
    }
    interrupt.abort();
    if let Some(line) = tally.line() {
        console.info(&line);
        steps.push(line);
    }

    let timed_out = timed_out.load(Ordering::SeqCst);
    let (end, answer, error, exit) = match result {
        Ok(TurnEnd::Answer(text)) => (
            TrajectoryEnd::Answer(text.clone()),
            Some(text),
            None,
            Exit::Answered,
        ),
        Ok(end) => {
            let reason = unfinished(&end, timed_out, options.timeout);
            (
                TrajectoryEnd::of_turn(&end),
                None,
                Some(reason),
                Exit::Unfinished,
            )
        }
        Err(ModelError::Llm(sendril_llm::LlmError::Cancelled)) if timed_out => {
            let reason = unfinished(&TurnEnd::Cancelled, true, options.timeout);
            (
                TrajectoryEnd::Cancelled,
                None,
                Some(reason),
                Exit::Unfinished,
            )
        }
        Err(error) => {
            let text = error.to_string();
            (
                TrajectoryEnd::Failed(text.clone()),
                None,
                Some(text),
                Exit::Endpoint,
            )
        }
    };
    let trajectory = recorder.finish(end);
    let report = RunReport {
        ok: exit == Exit::Answered,
        answer,
        steps,
        changes: changed,
        compactions,
        usage: Some(Usage::from(trajectory.totals().usage)),
        wall_ms: RunReport::wall(started.elapsed()),
        error,
    };
    Ok(RunOutcome {
        report,
        exit,
        trajectory,
    })
}

#[cfg(test)]
mod tests;
