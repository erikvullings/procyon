//! Sub-agents: the `task` tool hands a job to a nested turn with a conversation of its own.
//! Without a team it asks the coordinator's endpoint; with one, a member's. A sub-agent that may
//! change things does so under the run's permissions, in a git worktree of its own when there is
//! a repository, and what it changed is merged back and reported.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use async_trait::async_trait;
use schemars::JsonSchema;
use sendril_agent::compact::{TurnCompaction, compact_turn};
use sendril_agent::custom::CustomEntry;
use sendril_agent::os_sandbox;
use sendril_agent::{
    CallOutcome, CompactReason, ExecPack, FileChange, FileChangesPack, FileOpsPack, FilesPack,
    Message, ModelReply, PackPolicy, PlanBoard, Policy, Question as Interrupt, ResultFilter,
    SkillCatalogue, SubAgents, TokenUsage, ToolCalling, ToolContext, ToolEffect, ToolOutcome,
    ToolOutput, ToolPack, ToolRegistry, ToolSpec, TurnOptions, TypedTool, compose_system_prompt,
    fit_messages, redact_secrets, render_text, run_sub_agent,
};
use sendril_llm::{LlmError, LlmProbeRequest, LlmProbeTransport};
use serde::{Deserialize, Serialize};

use thiserror::Error;

use crate::approval::{ApprovalGate, Approver, Question};
use crate::background::Background;
use crate::changes::LocalChanges;
use crate::commands::LocalCommands;
use crate::contract::{Host, Offer, Terms, Who, answers};
use crate::error::CliError;
use crate::files::LocalFiles;
use crate::limit::{Machines, machine};
use crate::model::{Endpoint, EndpointSide, Room, generation, read_reply};
use crate::report::{MemberUse, Usage};
use crate::roles::{Access, Persona};
use crate::session::{
    Console, Keys, LimitError, RunOptions, agent_limit, commands_for, policy_for, sandbox_for, site,
};
use crate::steer::as_member;
use crate::steer::{Live, with_notes};
use crate::stop::Stop;
use crate::team::{Seat, public_url};
use crate::turns::Turns;
use crate::window::{ContextWindow, WindowSource, context_window};
use crate::workspace::Workspace;
use crate::worktree::{Changed, Worktree, merge};

/// What a sub-agent without a role is told.
const GENERAL: &str = "You are a sub-agent working in a folder. Do the job you are given, then \
     reply with what you found or did, briefly and with the paths that matter.";

/// Most bytes of earlier changes a reviewer is shown.
const REVIEW_BYTES: usize = 32 * 1024;

/// What a sub-agent is made of: the run's folder, permissions and person.
pub struct Shop {
    /// The run's workspace.
    pub workspace: Workspace,
    /// The run's settings.
    pub options: RunOptions,
    /// Who answers approvals.
    pub approver: Arc<dyn Approver>,
    /// The person's home folder.
    pub home: Option<PathBuf>,
    /// The `AGENTS.md` text of the workspace.
    pub instructions: String,
    /// The keys commands are kept from.
    pub keys: Keys,
    /// Whether the plan of a plan-mode run is approved.
    pub board: Arc<PlanBoard>,
    /// Where the person is told what is left on disk.
    pub console: Arc<dyn Console>,
    /// What the person types while members work.
    pub live: Arc<Live>,
    /// Where worktrees are made: a folder no sandboxed command of the run writes.
    pub scratch: PathBuf,
}

/// Most files without a diff a reviewer is told of.
const MAX_WRITTEN: usize = 50;

/// Why a job or a team cannot be started.
#[derive(Debug, Error)]
pub enum CrewError {
    /// The lead named somebody who is not there.
    #[error("there is no member {name}; give one of: {}", known.join(", "))]
    NoMember {
        /// Who was asked.
        name: String,
        /// Who is there.
        known: Vec<String>,
    },
    /// A team names a role nobody describes.
    #[error("{0} is neither a built-in role nor an agent of this workspace")]
    NoRole(String),
    /// Its tool list cannot be used.
    #[error(transparent)]
    Tools(#[from] LimitError),
    /// Its folder cannot be opened.
    #[error(transparent)]
    Folder(#[from] std::io::Error),
    /// Its commands cannot be sandboxed.
    #[error(transparent)]
    Setup(#[from] Box<CliError>),
}

/// A member of the run's team.
#[derive(Debug, Clone)]
pub struct Member {
    /// Its prompt and limits.
    pub persona: Persona,
    /// Where it may run; never empty.
    pub seats: Vec<Seat>,
}

/// One job for a sub-agent.
#[derive(Debug, Clone)]
pub struct Job {
    /// The member it is for.
    pub agent: Option<String>,
    /// A few words naming it.
    pub description: String,
    /// The whole job.
    pub prompt: String,
}

/// An approver whose questions say which sub-agent asks.
struct Named {
    inner: Arc<dyn Approver>,
    who: String,
}

#[async_trait]
impl Approver for Named {
    async fn ask(&self, question: &Question) -> bool {
        let mut question = question.clone();
        question.title = format!("{}: {}", self.who, question.title);
        self.inner.ask(&question).await
    }

    fn automatic(&self) -> bool {
        self.inner.automatic()
    }

    fn interactive(&self) -> bool {
        self.inner.interactive()
    }
}

/// Keeps `worktree`, whose changes did not all reach the workspace, and tells the person.
fn keep(worktree: Worktree, console: &dyn Console) -> PathBuf {
    let place = worktree.keep();
    console.info(&format!(
        "changes of a sub-agent were not all merged; they are kept in {}",
        place.display()
    ));
    place
}

/// The worktree of a job. A job dropped before its changes were merged (a stopped task that did
/// not end in time) leaves a worktree that holds some.
struct Held {
    worktree: Option<Worktree>,
    writes: bool,
    console: Arc<dyn Console>,
}

impl Drop for Held {
    fn drop(&mut self) {
        let Some(worktree) = self.worktree.take() else {
            return;
        };
        if self.writes && !worktree.changes().is_ok_and(|changes| changes.is_empty()) {
            keep(worktree, &*self.console);
        }
    }
}

/// One job counted on a machine.
struct Claim<'a> {
    busy: &'a Mutex<BTreeMap<String, usize>>,
    machine: String,
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        if let Some(jobs) = locked(self.busy).get_mut(&self.machine) {
            *jobs = jobs.saturating_sub(1);
        }
    }
}

/// How full a machine is, the least first: one where a call would wait comes last; otherwise the
/// jobs count against the calls it has room for, in hundredths.
fn load(waits: bool, jobs: usize, room: usize) -> (bool, usize) {
    (waits, jobs * 100 / room.max(1))
}

/// The sub-agents of a run.
pub struct Crew<T: LlmProbeTransport> {
    transport: Arc<T>,
    lead: Endpoint,
    calling: ToolCalling,
    shop: Shop,
    members: BTreeMap<String, Member>,
    machines: Option<Arc<Machines>>,
    /// The jobs running on each machine.
    busy: Mutex<BTreeMap<String, usize>>,
    spent: Mutex<BTreeMap<(String, String), MemberUse>>,
    /// What sub-agents merged or made, for the reviewer.
    ledger: Mutex<Vec<FileChange>>,
    /// When the work began: files written since may be a command's.
    started: SystemTime,
    /// Held shared by those who change files and alone by a tester.
    turns: Turns,
    merging: tokio::sync::Mutex<()>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The text of a change as the report and a reviewer read it; binary files are only named.
fn file_change(change: &Changed) -> Option<FileChange> {
    let text = |bytes: &Vec<u8>| std::str::from_utf8(bytes).ok().map(str::to_owned);
    match (&change.before, &change.after) {
        (before, Some(after)) => {
            let before = match before {
                Some(bytes) => Some(text(bytes)?),
                None => None,
            };
            Some(FileChange::between(
                &change.path,
                before.as_deref(),
                &text(after)?,
            ))
        }
        (Some(before), None) => Some(FileChange::deletion(&change.path, &text(before)?)),
        (None, None) => None,
    }
}

impl<T: LlmProbeTransport + 'static> Crew<T> {
    /// Sub-agents that ask `lead`'s endpoint unless they are a member with its own.
    pub fn new(
        transport: Arc<T>,
        lead: Endpoint,
        calling: ToolCalling,
        shop: Shop,
        members: BTreeMap<String, Member>,
        machines: Option<Arc<Machines>>,
    ) -> Self {
        Self {
            transport,
            lead,
            calling,
            shop,
            members,
            machines,
            busy: Mutex::default(),
            spent: Mutex::default(),
            ledger: Mutex::default(),
            started: SystemTime::now(),
            turns: Turns::default(),
            merging: tokio::sync::Mutex::default(),
        }
    }

    /// The members, by name.
    pub fn members(&self) -> &BTreeMap<String, Member> {
        &self.members
    }

    /// What each member has used so far.
    pub fn spent(&self) -> Vec<MemberUse> {
        locked(&self.spent).values().cloned().collect()
    }

    /// Who answers the approvals of foreground jobs.
    pub fn approver(&self) -> Arc<dyn Approver> {
        Arc::clone(&self.shop.approver)
    }

    /// What the job's member may do in this run.
    fn access(&self, persona: Option<&Persona>) -> Access {
        let options = &self.shop.options;
        let run = if options.plan && !self.shop.board.is_approved() {
            Access::Read
        } else if options.allow_edits || options.allow_exec {
            Access::Write
        } else {
            Access::Read
        };
        match (persona.map_or(Access::Write, |persona| persona.access), run) {
            (Access::Read, _) | (_, Access::Read) => Access::Read,
            // A tester builds and runs; without commands it can only read.
            (Access::Test, _) if !options.allow_exec => Access::Read,
            (wanted, _) => wanted,
        }
    }

    /// The flags of a member with `access`.
    fn narrowed(&self, access: Access) -> RunOptions {
        let options = &self.shop.options;
        RunOptions {
            // A tester's edits would be thrown away with its worktree, so it gets none.
            allow_edits: access == Access::Write && options.allow_edits,
            allow_exec: access != Access::Read && options.allow_exec,
            plan: false,
            ..options.clone()
        }
    }

    /// The tools `persona` has in this run now, or why its tool list cannot be used.
    pub fn offer(&self, persona: &Persona) -> Result<Offer, LimitError> {
        let narrowed = self.narrowed(self.access(Some(persona)));
        let tools = member_tools(narrowed.allow_edits, narrowed.allow_exec);
        let (limit, _) = agent_limit(persona.tools.as_deref(), &tools)?;
        Ok(Offer::of(
            &tools,
            &Terms {
                options: &self.shop.options,
                policy: &policy_for(&narrowed, false),
                after_plan: None,
                limit: &limit,
                host: Host {
                    changes: narrowed.allow_edits,
                    commands: narrowed.allow_exec,
                    web: false,
                    search: false,
                    answers: answers(&*self.shop.approver),
                },
                who: Who::Member,
            },
        ))
    }

    /// Where a job may run, those on a free machine first.
    fn seats(&self, job: &Job) -> Result<(Option<&Member>, Vec<Seat>), CrewError> {
        let Some(name) = &job.agent else {
            let lead = Seat {
                profile: "lead".to_owned(),
                request: self.lead.request(),
                calling: self.calling,
                context_window: Some(self.lead.window()),
                api_key_env: None,
                api_key_file: None,
            };
            return Ok((None, vec![lead]));
        };
        let member = self.members.get(name).ok_or_else(|| CrewError::NoMember {
            name: name.clone(),
            known: self.members.keys().cloned().collect(),
        })?;
        Ok((Some(member), member.seats.clone()))
    }

    /// Takes the seat whose machine has the most room left out of `seats`, and counts this one
    /// there until the claim is dropped.
    fn claim(&self, seats: &mut Vec<Seat>) -> Option<(Seat, Claim<'_>)> {
        let mut busy = locked(&self.busy);
        let on = |url: &str| {
            self.machines
                .as_ref()
                .map_or_else(|| machine(url), |machines| machines.on(url))
        };
        let index = (0..seats.len()).min_by_key(|index| {
            let url = &seats[*index].request.url;
            let waits = self
                .machines
                .as_ref()
                .is_some_and(|machines| !machines.is_free(url));
            let machine = on(url);
            let jobs = busy.get(&machine).copied().unwrap_or(0);
            let room = self
                .machines
                .as_ref()
                .map_or(1, |machines| machines.room(&machine));
            load(waits, jobs, room)
        })?;
        let seat = seats.remove(index);
        let machine = on(&seat.request.url);
        *busy.entry(machine.clone()).or_default() += 1;
        let claim = Claim {
            busy: &self.busy,
            machine,
        };
        Some((seat, claim))
    }

    /// Runs `job` and gives its report. `stop` ends it; `approver` answers its questions.
    pub async fn run(
        &self,
        ctx: &ToolContext<'_>,
        job: &Job,
        stop: &Stop,
        approver: Arc<dyn Approver>,
    ) -> ToolOutput {
        let name = job.agent.as_deref().unwrap_or("sub-agent");
        let step = format!("{name}: {}", job.description.trim());
        let (member, mut seats) = match self.seats(job) {
            Ok(found) => found,
            Err(reason) => return ToolOutput::error(step, reason),
        };
        let persona = member.map(|member| &member.persona);
        if let Some(persona) = persona.filter(|persona| !persona.requires.is_empty()) {
            match self.offer(persona) {
                Ok(offer) => {
                    if let Some(missing) = offer.missing(&persona.requires) {
                        return ToolOutput::error(
                            step,
                            format!("it was not started: {name} needs {missing}."),
                        );
                    }
                }
                Err(reason) => return ToolOutput::error(step, reason),
            }
        }
        let approver: Arc<dyn Approver> = Arc::new(Named {
            inner: approver,
            who: name.to_owned(),
        });
        let access = self.access(persona);
        // Who may work at the same time: see `Turns`.
        let waits = async {
            // The executors named in the same reply start first, wherever they are listed.
            if job.agent.is_some() && access != Access::Write {
                tokio::task::yield_now().await;
            }
            match persona.map(|persona| persona.access) {
                Some(Access::Test) => (None, Some(self.turns.test().await)),
                _ if job.agent.as_deref() == Some("reviewer") => {
                    self.turns.review().await;
                    (None, None)
                }
                _ if access == Access::Write => (Some(self.turns.write().await), None),
                _ => (None, None),
            }
        };
        let token = stop.token();
        let _turn = tokio::select! {
            held = waits => held,
            () = token.cancelled() => return ToolOutput::error(step, "it was stopped."),
        };

        let worktree = if access == Access::Read || !self.shop.options.worktrees {
            None
        } else {
            let (folder, secrets, under) = (
                self.shop.workspace.root().to_path_buf(),
                self.shop.options.allow_secrets,
                self.shop.scratch.clone(),
            );
            let made = tokio::task::spawn_blocking(move || {
                Worktree::create(&os_sandbox::plain_path(&folder), secrets, &under)
            })
            .await;
            match made {
                Ok(Ok(worktree)) => worktree,
                Ok(Err(error)) => {
                    return ToolOutput::error(step, format!("no worktree for it: {error}"));
                }
                Err(error) => return ToolOutput::error(step, error),
            }
        };

        let mut prompt = job.prompt.clone();
        if job.agent.as_deref() == Some("reviewer") {
            prompt.push_str(&self.changes_so_far().await);
        }
        let mut notes = String::new();
        let mut output = None;
        let mut held = Held {
            worktree,
            writes: access == Access::Write,
            console: Arc::clone(&self.shop.console),
        };
        while let Some((seat, _claim)) = self.claim(&mut seats) {
            let profile = seat.profile.clone();
            let worker = match self
                .worker(
                    seat,
                    persona,
                    access,
                    held.worktree.as_ref(),
                    stop,
                    &approver,
                )
                .await
            {
                Ok(worker) => worker,
                Err(reason) => return ToolOutput::error(step, reason),
            };
            // No number guessed by the lead cuts a job short: only the run's own limit does.
            let run = run_sub_agent(&worker, ctx, &step, &prompt, None);
            let _job = self.shop.live.job(name);
            let outcome: ToolOutcome<()> = as_member(name.to_owned(), run).await;
            self.count(name, &profile, &worker);
            let unreachable = worker.unreachable.load(Ordering::SeqCst);
            if unreachable {
                notes.push_str(&format!("The endpoint of {profile} cannot be reached.\n"));
            }
            if let ToolOutcome::Output(found) = outcome {
                output = Some(found);
            }
            if !unreachable {
                break;
            }
        }
        let Some(mut output) = output else {
            return ToolOutput::error(step, "it gave no result.");
        };
        if !notes.is_empty() {
            output.text = format!("{notes}{}", output.text);
        }
        if held.worktree.is_none() {
            self.remember(&output.changes);
        } else if access == Access::Write {
            self.bring_back(&mut held, &mut output).await;
        } else {
            output.changes.clear();
        }
        output
    }

    /// Merges what a sub-agent changed in its worktree into the workspace, when it finished.
    async fn bring_back(&self, held: &mut Held, output: &mut ToolOutput) {
        // What it changed in its own folder is not yet changed in the workspace.
        output.changes.clear();
        // Before the worktree is taken: a task dropped while it waits here keeps it.
        let _one_at_a_time = self.merging.lock().await;
        let Some(worktree) = held.worktree.take() else {
            return;
        };
        let changes = match worktree.changes() {
            Ok(changes) => changes,
            Err(error) => {
                let place = keep(worktree, &*self.shop.console);
                output.text.push_str(&format!(
                    "\n\nIts changes cannot be read ({error}); they are in {}.",
                    place.display()
                ));
                return;
            }
        };
        if !changes.ignored.is_empty() {
            output.text.push_str(&format!(
                "\n\nNot brought back, because git ignores it: {}.",
                changes.ignored.join(", ")
            ));
        }
        if changes.is_empty() {
            return;
        }
        if output.kind != CallOutcome::Ok {
            let place = keep(worktree, &*self.shop.console);
            output.text.push_str(&format!(
                "\n\nIt did not finish, so its changes were not merged; they are in {}.",
                place.display()
            ));
            return;
        }
        let merged = {
            let _alone = crate::changes::writing().await;
            merge(&self.shop.workspace, &self.shop.scratch, changes.files)
        };
        if !merged.applied.is_empty() {
            let names: Vec<&str> = merged.applied.iter().map(|c| c.path.as_str()).collect();
            output.text.push_str(&format!(
                "\n\nMerged into the workspace: {}.",
                names.join(", ")
            ));
            output
                .changes
                .extend(merged.applied.iter().filter_map(file_change));
            self.remember(&output.changes);
        }
        if merged.overlaps.is_empty() && changes.refused.is_empty() {
            return;
        }
        output.text.push_str(
            "\n\nNOT merged, because they overlap with other changes or are no plain files. Read \
             each and make the change that is still wanted:",
        );
        for (change, reason) in &merged.overlaps {
            let diff = file_change(change).map_or_else(String::new, |change| change.diff);
            output
                .text
                .push_str(&format!("\n- {}: {reason}\n{diff}", change.path));
        }
        for (path, reason) in &changes.refused {
            output.text.push_str(&format!("\n- {path}: {reason}"));
        }
        let place = keep(worktree, &*self.shop.console);
        output
            .text
            .push_str(&format!("\nIts files are in {}.", place.display()));
    }

    fn remember(&self, changes: &[FileChange]) {
        locked(&self.ledger).extend(changes.iter().cloned());
    }

    /// The diffs a reviewer is shown, the newest kept.
    async fn changes_so_far(&self) -> String {
        let (workspace, started) = (self.shop.workspace.clone(), self.started);
        // Looking through a large folder takes a while.
        let (written, more) = tokio::task::spawn_blocking(move || {
            crate::files::written_since(&workspace, started, MAX_WRITTEN)
        })
        .await
        .unwrap_or_default();
        let ledger = locked(&self.ledger);
        let others: Vec<String> = written
            .into_iter()
            .filter(|path| !ledger.iter().any(|change| &change.path == path))
            .collect();
        let others = if others.is_empty() && more == 0 {
            String::new()
        } else {
            let more = if more == 0 {
                String::new()
            } else {
                format!(" and {more} more")
            };
            format!(
                "\n\nAlso written since the work began, by commands or by the person, so without a \
                 diff (read them; files that were deleted are not listed): {}{more}.",
                others.join(", ")
            )
        };
        let mut shown: Vec<&str> = Vec::new();
        let mut bytes = 0;
        for diff in ledger.iter().rev().map(|change| &change.diff) {
            bytes += diff.len();
            if bytes > REVIEW_BYTES {
                break;
            }
            shown.push(diff);
        }
        if ledger.is_empty() {
            return others;
        }
        shown.reverse();
        let left_out = ledger.len() - shown.len();
        let note = if left_out == 0 {
            String::new()
        } else {
            format!(" ({left_out} older changes are left out)")
        };
        format!(
            "\n\nThe changes sub-agents made so far{note}:\n{}{others}",
            shown.join("\n")
        )
    }

    fn count(&self, member: &str, profile: &str, worker: &Worker<T>) {
        let spent = *locked(&worker.spent);
        if spent.calls == 0 {
            return;
        }
        let mut all = locked(&self.spent);
        let entry = all
            .entry((member.to_owned(), profile.to_owned()))
            .or_insert_with(|| MemberUse {
                member: member.to_owned(),
                profile: profile.to_owned(),
                model: worker.request.model.clone(),
                endpoint: public_url(&worker.request.url),
                calls: 0,
                usage: Usage::default(),
            });
        entry.calls += spent.calls;
        entry.usage.add(spent.usage);
    }

    /// The sub-agent of one seat.
    async fn worker(
        &self,
        seat: Seat,
        persona: Option<&Persona>,
        access: Access,
        worktree: Option<&Worktree>,
        stop: &Stop,
        approver: &Arc<dyn Approver>,
    ) -> Result<Worker<T>, CrewError> {
        let options = &self.shop.options;
        let own = match worktree {
            Some(worktree) => Some(Workspace::open(&worktree.workspace())?),
            None => None,
        };
        let narrowed = self.narrowed(access);
        let (edits, exec) = (narrowed.allow_edits, narrowed.allow_exec);
        let folder = own.clone().unwrap_or_else(|| self.shop.workspace.clone());
        let commands = if exec {
            let mut sandbox =
                sandbox_for(&narrowed, &folder, self.shop.home.as_deref()).map_err(Box::new)?;
            // The worktree holds no secrets, but the folders it was made of do.
            if let Some(worktree) = worktree
                && !options.allow_secrets
            {
                sandbox = sandbox.map(|sandbox| {
                    sandbox
                        .hiding_secrets_of(self.shop.workspace.root())
                        .hiding_secrets_of(worktree.repository())
                });
            }
            Some(commands_for(
                options,
                &folder,
                approver,
                self.shop.home.as_deref(),
                sandbox,
                &self.shop.keys,
            ))
        } else {
            None
        };
        let shared = worktree.is_none();
        let window = match seat.context_window {
            Some(window) => window,
            None => {
                context_window(None, &*self.transport, &seat.request, &stop.token())
                    .await
                    .tokens
            }
        };
        let window = ContextWindow {
            tokens: window,
            source: WindowSource::Setting,
        };
        let mut worker = Worker {
            transport: Arc::clone(&self.transport),
            calling: seat.calling,
            request: seat.request,
            window,
            room: Room {
                conversation_bytes: 0,
                side_input_bytes: window.side_input_bytes(),
            },
            stop: stop.clone(),
            spent: Mutex::default(),
            replied: AtomicBool::new(false),
            unreachable: AtomicBool::new(false),
            system: String::new(),
            policy: policy_for(&narrowed, false),
            max_steps: options.max_steps,
            edits,
            exec,
            changes: edits.then(|| LocalChanges::new(folder.clone(), Arc::clone(approver))),
            commands,
            live: Arc::clone(&self.shop.live),
            first_note: self.shop.live.count(),
            heard: Mutex::default(),
            gate: ApprovalGate::new(
                Arc::clone(approver),
                site(&folder, self.shop.home.as_deref()),
            ),
            files: own.map(LocalFiles::new),
        };
        let limit = persona.and_then(|persona| persona.tools.as_deref());
        let (denied, _) = agent_limit(limit, &member_tools(edits, exec))?;
        worker.policy.rules.extend(denied);
        worker.system = system(persona, access, &worker, shared, &self.shop.instructions);
        worker.room.conversation_bytes = window.conversation_budget(worker.fixed_bytes());
        Ok(worker)
    }
}

/// The instructions of a sub-agent.
fn system<T: LlmProbeTransport>(
    persona: Option<&Persona>,
    access: Access,
    worker: &Worker<T>,
    shared: bool,
    instructions: &str,
) -> String {
    let mut system = persona
        .map_or(GENERAL, |persona| &persona.prompt)
        .to_owned();
    system.push_str(" Paths are relative to the folder and cannot leave it. ");
    system.push_str(match (worker.edits, worker.exec, access) {
        (true, true, _) => "You can change files and run commands.",
        (true, false, _) => "You can change files; you cannot run commands.",
        (false, true, Access::Test) if shared => {
            "You can run commands, in the person's own folder: change no files."
        }
        (false, true, Access::Test) => {
            "You can run commands; whatever you change in the files is thrown away."
        }
        (false, true, _) => "You can run commands.",
        (false, false, _) => "You can only read.",
    });
    system.push_str(" Nobody can answer questions.");
    if !instructions.is_empty() {
        system.push_str("\n\n");
        system.push_str(instructions);
    }
    system
}

/// What one sub-agent has used.
#[derive(Debug, Clone, Copy, Default)]
struct Spent {
    calls: u64,
    usage: TokenUsage,
}

/// One sub-agent: its model and what it works with.
struct Worker<T: LlmProbeTransport> {
    transport: Arc<T>,
    request: LlmProbeRequest,
    calling: ToolCalling,
    window: ContextWindow,
    /// What its conversation may take.
    room: Room,
    stop: Stop,
    spent: Mutex<Spent>,
    /// The model has answered at least once.
    replied: AtomicBool,
    /// It never answered because it cannot be reached.
    unreachable: AtomicBool,
    system: String,
    policy: Policy,
    max_steps: Option<usize>,
    edits: bool,
    exec: bool,
    files: Option<LocalFiles>,
    changes: Option<LocalChanges>,
    commands: Option<LocalCommands>,
    gate: ApprovalGate,
    live: Arc<Live>,
    /// The notes before this one came before the job.
    first_note: usize,
    /// The notes of this job, and where in its conversation each arrived.
    heard: Mutex<Vec<(usize, String)>>,
}

/// The tools of a sub-agent that may change files (`edits`) and run commands (`exec`).
fn member_tools(edits: bool, exec: bool) -> ToolRegistry<()> {
    let files = FilesPack::default();
    let mut packs: Vec<&dyn ToolPack<()>> = vec![&files];
    if edits {
        packs.push(&FileChangesPack);
        packs.push(&FileOpsPack);
    }
    if exec {
        packs.push(&ExecPack);
    }
    let policy = PackPolicy {
        file_changes: edits,
        exec,
        ..PackPolicy::default()
    };
    let (mut registry, _) = ToolRegistry::from_packs(&packs, &policy);
    registry.set_hidden("summarize_file", true);
    registry
}

impl<T: LlmProbeTransport> Worker<T> {
    /// What every call carries besides the conversation: the instructions and the tools.
    fn fixed_bytes(&self) -> usize {
        let registry = member_tools(self.edits, self.exec);
        let skills = SkillCatalogue::default();
        let tools = registry.specs_for(self.calling);
        compose_system_prompt(&self.system, &registry, self.calling, &skills).len()
            + tools
                .iter()
                .map(|tool| {
                    tool.name.len() + tool.description.len() + tool.schema.to_string().len()
                })
                .sum::<usize>()
    }
}

#[async_trait]
impl<T: LlmProbeTransport> SubAgents for Worker<T> {
    fn calling(&self) -> ToolCalling {
        self.calling
    }

    fn system(&self) -> String {
        self.system.clone()
    }

    fn max_steps(&self) -> usize {
        // The run's limit, if it has one; whether the member only reads makes no difference.
        self.max_steps.unwrap_or(usize::MAX)
    }

    fn registry(&self) -> ToolRegistry<()> {
        member_tools(self.edits, self.exec)
    }

    fn turn_options(&self) -> TurnOptions {
        TurnOptions {
            context_window: Some(self.window.tokens),
            filter_result: Some(ResultFilter::new(redact_secrets)),
            policy: Some(self.policy.clone()),
            ..TurnOptions::default()
        }
    }

    fn workplace<'a>(&'a self, ctx: ToolContext<'a>) -> ToolContext<'a> {
        ToolContext {
            files: match &self.files {
                Some(files) => Some(files),
                None => ctx.files,
            },
            changes: self
                .changes
                .as_ref()
                .map(|changes| changes as &dyn sendril_agent::FileChanges),
            commands: self
                .commands
                .as_ref()
                .map(|commands| commands as &dyn sendril_agent::CommandRunner),
            permission_gate: Some(&self.gate),
            ..ctx
        }
    }

    fn is_cancelled(&self) -> bool {
        self.stop.is_stopped()
    }

    /// A job has no step limit, so a long one is summarised like the lead's turn.
    async fn compact(&self, messages: &[Message], reason: CompactReason) -> Option<TurnCompaction> {
        let token = self.stop.token();
        let side = EndpointSide::new(&*self.transport, &self.request, &token, self.room);
        // Without a summary the oldest steps are left out of the call.
        compact_turn(messages, self.room.conversation_bytes, reason, &side)
            .await
            .ok()
            .flatten()
    }

    async fn generate(
        &self,
        system: &str,
        messages: &[Message],
        tools: &[ToolSpec],
    ) -> Result<ModelReply, String> {
        let limit = self.room.conversation_bytes;
        let fitted = (render_text(messages).len() > limit).then(|| fit_messages(messages, limit));
        let messages = fitted.as_deref().unwrap_or(messages);
        let messages = {
            let mut heard = locked(&self.heard);
            let new = self.live.since(self.first_note + heard.len());
            with_notes(messages, &mut heard, new)
        };
        let generation = generation(system, messages, tools, self.calling);
        let outcome = self
            .transport
            .generate_chat_streamed(&self.request, &generation, &self.stop.token(), &mut |_| {})
            .await
            .map_err(|error| {
                if !self.replied.load(Ordering::SeqCst)
                    && matches!(error, LlmError::Transport | LlmError::ModelUnavailable)
                {
                    self.unreachable.store(true, Ordering::SeqCst);
                }
                error.to_string()
            })?;
        self.replied.store(true, Ordering::SeqCst);
        let (reply, usage) = read_reply(outcome).map_err(|error| error.to_string())?;
        let mut spent = locked(&self.spent);
        spent.calls += 1;
        spent.usage = spent.usage.plus(usage.unwrap_or_default());
        drop(spent);
        Ok(reply)
    }
}

/// Arguments of `task`.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct TaskArgs {
    /// A few words naming the job, shown to the person.
    description: String,
    /// The whole job: the sub-agent sees nothing of this conversation, so include every detail it
    /// needs (paths, names, which files are its to change, what to report back).
    prompt: String,
    /// The team member to do it, as the instructions name them.
    agent: Option<String>,
    /// Do not wait for it: the turn can end, and its report comes with a later message.
    background: Option<bool>,
}

/// The `task` tool.
pub struct Delegate<T: LlmProbeTransport> {
    /// Who does the jobs.
    pub crew: Arc<Crew<T>>,
    /// The turn's stop signal.
    pub stop: Stop,
    /// Where jobs left working go; only a chat has it.
    pub background: Option<Arc<Background>>,
}

#[async_trait]
impl<T: LlmProbeTransport + 'static> TypedTool<Interrupt> for Delegate<T> {
    type Args = TaskArgs;

    fn name(&self) -> &'static str {
        "task"
    }

    fn description(&self) -> &'static str {
        "Hands a self-contained job to a sub-agent with its own context and file tools; it may \
         change files and run commands as far as you may. It sees nothing of this conversation, \
         so give it the whole job in `prompt`; you get back only its final answer and what it \
         changed. Several `task` calls in one reply run side by side: give each its own files."
    }

    /// Each change a sub-agent makes is approved on its own, so the call itself asks nothing
    /// and several run side by side.
    fn effect(&self) -> ToolEffect {
        ToolEffect::ReadOnly
    }

    /// A call whose reply is asked again must not have changed anything already.
    fn starts_early(&self) -> bool {
        self.crew.access(None) == Access::Read && self.background.is_none()
    }

    fn input_schema(&self) -> serde_json::Value {
        let mut schema = serde_json::to_value(schemars::schema_for!(TaskArgs)).unwrap_or_default();
        if let Some(properties) = schema
            .get_mut("properties")
            .and_then(serde_json::Value::as_object_mut)
        {
            if self.crew.members().is_empty() {
                properties.remove("agent");
            }
            if self.background.is_none() {
                properties.remove("background");
            }
        }
        schema
    }

    async fn run_typed(&self, ctx: &ToolContext<'_>, args: TaskArgs) -> ToolOutcome<Interrupt> {
        if args.prompt.trim().is_empty() {
            return ToolOutcome::error("Sub-agent", "give the job in `prompt`.");
        }
        let job = Job {
            agent: args.agent.filter(|agent| !agent.trim().is_empty()),
            description: args.description,
            prompt: args.prompt,
        };
        let Some(background) = self
            .background
            .as_ref()
            .filter(|_| args.background == Some(true))
        else {
            return ToolOutcome::Output(
                self.crew
                    .run(ctx, &job, &self.stop, self.crew.approver())
                    .await,
            );
        };
        let title = format!(
            "{}: {}",
            job.agent.as_deref().unwrap_or("sub-agent"),
            job.description.trim()
        );
        let crew = Arc::clone(&self.crew);
        let id = background.spawn(
            &title,
            self.crew.approver(),
            move |stop, approver| async move {
                let skills = SkillCatalogue::default();
                let files = LocalFiles::new(crew.shop.workspace.clone());
                let ctx = ToolContext {
                    files: Some(&files),
                    ..ToolContext::new(&skills)
                };
                crew.run(&ctx, &job, &stop, approver).await
            },
        );
        ToolOutcome::output(
            format!("Started task {id} in the background: {title}"),
            format!(
                "Task {id} runs in the background. Its report comes with a later message of the \
                 person; do not wait for it."
            ),
        )
    }
}

/// The members a coordinator may name, from the run's custom agents.
pub fn members(
    seats: BTreeMap<String, Vec<Seat>>,
    custom: &[CustomEntry],
) -> Result<BTreeMap<String, Member>, CrewError> {
    seats
        .into_iter()
        .map(|(name, seats)| {
            let persona = crate::roles::persona(&name, custom)
                .ok_or_else(|| CrewError::NoRole(name.clone()))?;
            Ok((name, Member { persona, seats }))
        })
        .collect()
}

/// What a team's coordinator is told about its members.
pub fn lead_section(name: &str, members: &BTreeMap<String, Member>) -> String {
    let mut section = format!(
        "You lead the team {name}. You talk to the person, plan the work (keep a todo list), \
         hand jobs to members with `task` (`agent`), and check what they report. The members:"
    );
    for (member, Member { persona, .. }) in members {
        section.push_str(&format!("\n- {member}: {}", persona.description));
    }
    section
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_goes_where_there_is_room_not_where_the_fewest_jobs_are() {
        let (large, small) = (load(false, 2, 4), load(false, 1, 1));
        assert!(large < small);
        assert!(load(false, 9, 4) < load(true, 1, 4));
    }

    struct Quiet;

    impl Console for Quiet {
        fn answer(&self, _: &str) {}
        fn info(&self, _: &str) {}
    }

    #[test]
    fn a_job_dropped_midway_leaves_a_worktree_that_holds_changes() {
        let repo = tempfile::tempdir().expect("repo");
        for arguments in [
            &["init", "-q"][..],
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.invalid",
                "commit",
                "-qm",
                "start",
                "--allow-empty",
            ],
        ] {
            let done = std::process::Command::new("git")
                .arg("-C")
                .arg(repo.path())
                .args(arguments)
                .status()
                .expect("git");
            assert!(done.success());
        }
        let under = tempfile::tempdir().expect("under");
        for writes in [false, true] {
            let worktree = Worktree::create(repo.path(), false, under.path())
                .expect("made")
                .expect("in git");
            let own = worktree.workspace();
            std::fs::write(own.join("new.txt"), "x").expect("write");
            drop(Held {
                worktree: Some(worktree),
                writes,
                console: Arc::new(Quiet),
            });
            assert_eq!(own.join("new.txt").exists(), writes);
        }
    }
}
