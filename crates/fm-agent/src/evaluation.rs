//! Offline A/B evaluation with replayed tool results (task 0411).
//!
//! The [cassette](crate::cassette) replays *model* replies, which pins the model, so it cannot
//! tell whether a changed prompt or tool description is better. This does the opposite: the model
//! runs live and the *world* is replayed. [`record_tools`] records each tool call of a run into a
//! [`ToolRecording`]; [`replay_tools`] answers a model's calls from it, so a recorded task runs
//! again against [`Variant`]s without touching files or the network. [`evaluate`] runs every task
//! several times per variant and [`accept`] says whether a variant is at least as good as the
//! baseline.
//!
//! Nothing records unless a harness asks it to, and no host does. A recording holds what the
//! tools returned, so file contents: it is refused when it holds anything that looks like a
//! secret, and belongs on the machine it was made on unless it is small and has been read.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::cassette::CassetteError;
use crate::dialect::Dialect;
use crate::redact::{redact_secrets, secret_line};
use crate::registry::sorted_keys;
use crate::tool::ArgumentError;
use crate::{
    AgentTool, CallOutcome, FileChange, Footprint, Message, ModelReply, Reasoning, ReplySink,
    ResultFilter, Scope, SkillCatalogue, TokenUsage, ToolCallRecord, ToolCalling, ToolClass,
    ToolContext, ToolEffect, ToolOutcome, ToolOutput, ToolRegistry, ToolSpec, TurnEnd, TurnEvent,
    TurnHost, TurnOptions, TurnSignal, run_turn,
};

/// The format of a recording.
pub const RECORDING_VERSION: u32 = 1;
/// Fewest runs of a task per variant before a variant may be accepted.
pub const MIN_REPETITIONS: usize = 3;
/// Tools that only read the variant's own skills, so they run for real.
const SKILL_TOOLS: [&str; 3] = ["read_skill", "read_skill_file", "find_skill"];
/// Arguments that only choose a part of what is read, which a loose match ignores.
const RANGE_ARGUMENTS: [&str; 3] = ["offset", "limit", "max_bytes"];
/// What a call that was not recorded is answered with.
const NOT_RECORDED: &str = "Error: not in recording. This call was not part of the recorded task.";

/// One recorded tool call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedCall {
    /// The tool's canonical name.
    pub tool: String,
    /// The arguments as the tool reads them: aliases resolved, keys sorted.
    pub arguments: Value,
    /// The result the model was given.
    pub text: String,
    /// How the call ended.
    pub outcome: CallOutcome,
    /// The paths it read, from its footprint; empty when it names none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reads: Vec<String>,
    /// The paths it wrote, likewise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub writes: Vec<String>,
    /// The files it changed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<FileChange>,
}

fn named_paths(scope: Scope) -> Vec<String> {
    match scope {
        Scope::Paths(paths) => paths,
        Scope::Nothing | Scope::Anything => Vec::new(),
    }
}

/// The tool calls of a recorded task, in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolRecording {
    /// [`RECORDING_VERSION`] when written.
    pub version: u32,
    /// The calls.
    pub calls: Vec<RecordedCall>,
}

impl Default for ToolRecording {
    fn default() -> Self {
        Self {
            version: RECORDING_VERSION,
            calls: Vec::new(),
        }
    }
}

impl ToolRecording {
    /// The recording as JSON, refused when it holds anything redaction would remove.
    pub fn to_json(&self) -> Result<String, CassetteError> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|error| CassetteError::Invalid(error.to_string()))?;
        match secret_line(&json) {
            Some(line) => Err(CassetteError::Secret { line }),
            None => Ok(json),
        }
    }

    /// Reads a recording of a version this build knows.
    pub fn from_json(text: &str) -> Result<Self, CassetteError> {
        let recording: Self = serde_json::from_str(text)
            .map_err(|error| CassetteError::Invalid(error.to_string()))?;
        if recording.version == RECORDING_VERSION {
            Ok(recording)
        } else {
            Err(CassetteError::Version {
                found: recording.version.into(),
                expected: RECORDING_VERSION,
            })
        }
    }

    /// Writes the recording; nothing is written when it is refused.
    pub fn write(&self, path: &Path) -> Result<(), CassetteError> {
        std::fs::write(path, self.to_json()?).map_err(|error| CassetteError::Io(error.to_string()))
    }

    /// Reads the recording at `path`.
    pub fn read(path: &Path) -> Result<Self, CassetteError> {
        let text =
            std::fs::read_to_string(path).map_err(|error| CassetteError::Io(error.to_string()))?;
        Self::from_json(&text)
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The arguments as `tool` reads them, so that two spellings of one call are the same call.
fn normalized<I>(tool: &dyn AgentTool<I>, arguments: &Value) -> Value {
    let arguments = tool
        .normalize_arguments(arguments.clone())
        .unwrap_or_else(|_| arguments.clone());
    sorted_keys(arguments)
}

/// The recording a run adds to.
pub type Recorded = Arc<Mutex<ToolRecording>>;

/// `registry` whose tools run as before and record each call.
pub fn record_tools<I: Send + 'static>(registry: &ToolRegistry<I>) -> (ToolRegistry<I>, Recorded) {
    let recorded = Recorded::default();
    let wrapped = registry.wrap_tools(|tool| {
        Arc::new(Wrapped {
            inner: tool,
            world: Play::Record(Arc::clone(&recorded)),
        })
    });
    (wrapped, recorded)
}

/// The answers a replayed run gives, and how often it had none.
#[derive(Debug)]
pub struct ReplayWorld {
    recording: ToolRecording,
    /// Whether a read may be answered with another part of the same file.
    loose: bool,
    /// Which recorded calls were given already.
    given: Mutex<Vec<bool>>,
    divergences: Mutex<u32>,
}

impl ReplayWorld {
    /// The calls the recording had no answer for.
    pub fn divergences(&self) -> u32 {
        *locked(&self.divergences)
    }

    /// The recorded answer to a call: the first not yet given that is the same call, else the last
    /// that is. With loose matching, a read-only call may also take the answer to a call that
    /// differs only in which part it reads ([`RANGE_ARGUMENTS`]).
    fn answer<I>(&self, tool: &dyn AgentTool<I>, arguments: &Value) -> Option<RecordedCall> {
        let name = tool.name();
        let arguments = normalized(tool, arguments);
        let same = |call: &RecordedCall| call.tool == name && call.arguments == arguments;
        let whole = |arguments: &Value| {
            let mut arguments = arguments.clone();
            if let Value::Object(map) = &mut arguments {
                map.retain(|key, _| !RANGE_ARGUMENTS.contains(&key.as_str()));
            }
            arguments
        };
        let loose =
            (self.loose && tool.effect() == ToolEffect::ReadOnly).then(|| whole(&arguments));
        let near = |call: &RecordedCall| {
            call.tool == name && loose.as_ref() == Some(&whole(&call.arguments))
        };
        let mut given = locked(&self.given);
        let calls = &self.recording.calls;
        let pick = |matches: &dyn Fn(&RecordedCall) -> bool, given: &[bool]| {
            (0..calls.len())
                .find(|&index| !given[index] && matches(&calls[index]))
                .or_else(|| (0..calls.len()).rev().find(|&index| matches(&calls[index])))
        };
        let index = pick(&same, &given).or_else(|| pick(&near, &given))?;
        given[index] = true;
        Some(calls[index].clone())
    }
}

/// `registry` whose tools answer from `recording` and never run.
pub fn replay_tools<I: Send + 'static>(
    registry: &ToolRegistry<I>,
    recording: ToolRecording,
    loose: bool,
) -> (ToolRegistry<I>, Arc<ReplayWorld>) {
    let world = Arc::new(ReplayWorld {
        given: Mutex::new(vec![false; recording.calls.len()]),
        recording,
        loose,
        divergences: Mutex::default(),
    });
    let wrapped = registry.wrap_tools(|tool| {
        if SKILL_TOOLS.contains(&tool.name().as_ref()) {
            return tool;
        }
        Arc::new(Wrapped {
            inner: tool,
            world: Play::Replay(Arc::clone(&world)),
        })
    });
    (wrapped, world)
}

enum Play {
    Record(Recorded),
    Replay(Arc<ReplayWorld>),
}

/// A tool that is recorded, or replayed in place of running.
struct Wrapped<I> {
    inner: Arc<dyn AgentTool<I>>,
    world: Play,
}

#[async_trait]
impl<I: Send + 'static> AgentTool<I> for Wrapped<I> {
    fn name(&self) -> Cow<'static, str> {
        self.inner.name()
    }
    fn description(&self) -> Cow<'static, str> {
        self.inner.description()
    }
    fn input_schema(&self) -> Value {
        self.inner.input_schema()
    }
    fn effect(&self) -> ToolEffect {
        self.inner.effect()
    }
    fn footprint(&self, args: &Value) -> Footprint {
        self.inner.footprint(args)
    }
    fn class(&self) -> ToolClass {
        self.inner.class()
    }
    // A replayed call changes nothing, so there is nobody to ask.
    fn asks_person(&self) -> bool {
        matches!(self.world, Play::Replay(_)) || self.inner.asks_person()
    }
    fn starts_early(&self) -> bool {
        false
    }
    fn subjects(&self, args: &Value) -> Vec<String> {
        self.inner.subjects(args)
    }
    fn normalize_arguments(&self, args: Value) -> Result<Value, ArgumentError> {
        self.inner.normalize_arguments(args)
    }

    async fn run(&self, ctx: &ToolContext<'_>, args: Value) -> ToolOutcome<I> {
        let name = self.inner.name();
        match &self.world {
            Play::Record(into) => {
                let arguments = normalized(self.inner.as_ref(), &args);
                let footprint = self.inner.footprint(&arguments);
                let outcome = self.inner.run(ctx, args).await;
                // A call that stopped for the person has no result to give again.
                if let ToolOutcome::Output(output) = &outcome {
                    locked(into).calls.push(RecordedCall {
                        tool: name.into_owned(),
                        arguments,
                        reads: named_paths(footprint.reads),
                        writes: named_paths(footprint.writes),
                        text: output.text.clone(),
                        outcome: output.kind,
                        changes: output.changes.clone(),
                    });
                }
                outcome
            }
            Play::Replay(world) => {
                let step = format!("Replayed {name}");
                let output = match world.answer(self.inner.as_ref(), &args) {
                    Some(call) => {
                        let mut output = ToolOutput::new(step, call.text);
                        output.kind = call.outcome;
                        output.changes = call.changes;
                        output
                    }
                    None => {
                        *locked(&world.divergences) += 1;
                        ToolOutput::error(step, NOT_RECORDED)
                    }
                };
                ToolOutcome::Output(output)
            }
        }
    }
}

/// A model that is run for real.
#[async_trait]
pub trait LiveModel: Send {
    /// How its endpoint calls tools.
    fn calling(&self) -> ToolCalling;
    /// The next reply to the conversation, with what it used when the endpoint says.
    async fn reply(
        &mut self,
        system: &str,
        tools: &[ToolSpec],
        messages: &[Message],
    ) -> Result<(ModelReply, Option<TokenUsage>), String>;
}

/// What a final answer must be.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnswerCheck {
    /// It holds this text.
    Contains(String),
    /// This regular expression matches in it.
    Matches(String),
    /// It is JSON that fits this schema.
    Schema(Value),
}

impl AnswerCheck {
    fn holds(&self, answer: &str) -> bool {
        match self {
            Self::Contains(text) => answer.contains(text),
            Self::Matches(pattern) => {
                regex::Regex::new(pattern).is_ok_and(|regex| regex.is_match(answer))
            }
            Self::Schema(schema) => serde_json::from_str(answer)
                .is_ok_and(|value| crate::schema_check::validate(schema, &value).is_ok()),
        }
    }
}

/// How a run of a task is judged.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grader {
    /// What the final answer must be; all of them.
    pub answer: Vec<AnswerCheck>,
    /// Exactly the files that must have changed.
    pub changed: Vec<String>,
}

/// What a run may spend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Budget {
    /// Model calls that made tool calls.
    pub max_steps: usize,
    /// Tokens sent and written.
    pub max_tokens: u64,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            max_steps: 20,
            max_tokens: 200_000,
        }
    }
}

/// A task to run again and again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvalTask {
    /// Its name in the report.
    pub name: String,
    /// What the person asks.
    pub prompt: String,
    /// The world the tools answer from.
    #[serde(default)]
    pub recording: ToolRecording,
    /// Answer a read of another part of a recorded file with what was recorded.
    #[serde(default = "loose_by_default")]
    pub loose: bool,
    /// How it is judged.
    #[serde(default)]
    pub grader: Grader,
    /// What it may spend.
    #[serde(default)]
    pub budget: Budget,
}

fn loose_by_default() -> bool {
    true
}

/// What is changed against the harness as it is.
#[derive(Debug, Clone, Default)]
pub struct Variant {
    /// Its name in the report.
    pub name: String,
    /// The system prompt in place of the base one.
    pub system_prompt: Option<String>,
    /// Tool descriptions, by canonical name.
    pub descriptions: BTreeMap<String, String>,
    /// The skills offered.
    pub skills: Option<SkillCatalogue>,
    /// Lessons (task 0410) given with the system prompt.
    pub lessons: Vec<String>,
    /// The names the tools are presented in (task 0423).
    pub dialect: Option<Dialect>,
}

/// One run of one task.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Run {
    /// The task.
    pub task: String,
    /// It answered, met the grader and stayed in budget.
    pub passed: bool,
    /// Model calls.
    pub steps: u32,
    /// Tokens sent and written; estimated from the text when the endpoint reports none.
    pub tokens: u64,
    /// Calls the recording had no answer for.
    pub divergences: u32,
    /// Weighted friction per tool call (task 0408).
    pub friction: f64,
    /// Why the model could not be asked.
    pub error: Option<String>,
}

/// Every run of one variant.
#[derive(Debug, Clone, PartialEq)]
pub struct VariantReport {
    /// The variant.
    pub name: String,
    /// Its runs.
    pub runs: Vec<Run>,
}

impl VariantReport {
    fn mean(&self, of: impl Fn(&Run) -> f64) -> f64 {
        if self.runs.is_empty() {
            return 0.0;
        }
        self.runs.iter().map(of).sum::<f64>() / self.runs.len() as f64
    }

    /// The fewest runs any task has.
    fn fewest_runs(&self) -> usize {
        let mut runs: BTreeMap<&str, usize> = BTreeMap::new();
        for run in &self.runs {
            *runs.entry(&run.task).or_default() += 1;
        }
        runs.into_values().min().unwrap_or(0)
    }

    /// The standard deviation over the runs.
    fn spread(&self, of: impl Fn(&Run) -> f64 + Copy) -> f64 {
        let mean = self.mean(of);
        self.mean(|run| (of(run) - mean).powi(2)).sqrt()
    }

    /// The share of runs that passed.
    pub fn pass_rate(&self) -> f64 {
        self.mean(|run| f64::from(u8::from(run.passed)))
    }

    /// Mean model calls.
    pub fn mean_steps(&self) -> f64 {
        self.mean(|run| f64::from(run.steps))
    }

    /// Mean tokens.
    pub fn mean_tokens(&self) -> f64 {
        self.mean(|run| run.tokens as f64)
    }

    /// Mean friction.
    pub fn mean_friction(&self) -> f64 {
        self.mean(|run| run.friction)
    }

    /// All divergences.
    pub fn divergences(&self) -> u32 {
        self.runs.iter().map(|run| run.divergences).sum()
    }

    /// One line, with the difference from `baseline`.
    pub fn line(&self, baseline: &Self) -> String {
        format!(
            "{}: passed {:.0}% ({:+.0}), {:.1}±{:.1} steps ({:+.1}), {:.0}±{:.0} tokens \
             ({:+.0}), friction {:.2} ({:+.2}), {} divergences",
            self.name,
            self.pass_rate() * 100.0,
            (self.pass_rate() - baseline.pass_rate()) * 100.0,
            self.mean_steps(),
            self.spread(|run| f64::from(run.steps)),
            self.mean_steps() - baseline.mean_steps(),
            self.mean_tokens(),
            self.spread(|run| run.tokens as f64),
            self.mean_tokens() - baseline.mean_tokens(),
            self.mean_friction(),
            self.mean_friction() - baseline.mean_friction(),
            self.divergences(),
        )
    }
}

/// Whether `variant` is at least as good as `baseline`: it passes no less often, and takes no more
/// steps or tokens than `tolerance` (0.1 is 10%) allows. `Err` says why not.
pub fn accept(
    baseline: &VariantReport,
    variant: &VariantReport,
    tolerance: f64,
) -> Result<(), String> {
    let runs = baseline.fewest_runs().min(variant.fewest_runs());
    if runs < MIN_REPETITIONS {
        return Err(format!("too few runs of a task to judge ({runs})"));
    }
    if baseline
        .runs
        .iter()
        .chain(&variant.runs)
        .any(|run| run.error.is_some())
    {
        return Err("a run could not ask the model".to_owned());
    }
    if variant.pass_rate() < baseline.pass_rate() {
        return Err("it passes less often".to_owned());
    }
    if variant.mean_steps() > baseline.mean_steps() * (1.0 + tolerance) {
        return Err("it takes more steps".to_owned());
    }
    if variant.mean_tokens() > baseline.mean_tokens() * (1.0 + tolerance) {
        return Err("it uses more tokens".to_owned());
    }
    Ok(())
}

/// Runs every task `repetitions` times for each variant, the first being the baseline. Tools never
/// run: `registry` only says what the tools are.
pub async fn evaluate<I: Send + 'static>(
    tasks: &[EvalTask],
    registry: &ToolRegistry<I>,
    base_prompt: &str,
    variants: &[Variant],
    repetitions: usize,
    model: &mut dyn LiveModel,
) -> Vec<VariantReport> {
    let mut reports = Vec::with_capacity(variants.len());
    for variant in variants {
        let mut runs = Vec::with_capacity(tasks.len() * repetitions);
        for task in tasks {
            for _ in 0..repetitions {
                runs.push(run_task(task, registry, base_prompt, variant, model).await);
            }
        }
        reports.push(VariantReport {
            name: variant.name.clone(),
            runs,
        });
    }
    reports
}

/// Runs `prompt` once for real and records what the tools said, to make an [`EvalTask`] of. The
/// tools of `registry` do run, with what `context` gives them: give it read-only access unless the
/// task is meant to change files.
pub async fn record<I: Send + 'static>(
    prompt: &str,
    registry: &ToolRegistry<I>,
    context: &ToolContext<'_>,
    base_prompt: &str,
    model: &mut dyn LiveModel,
) -> Result<ToolRecording, String> {
    let (registry, recorded) = record_tools(registry);
    let calling = model.calling();
    let mut host = EvalHost::new(
        model,
        crate::compose_system_prompt(base_prompt, &registry, calling, context.skills),
        &registry,
        prompt,
    );
    let options = TurnOptions {
        max_steps: Budget::default().max_steps,
        filter_result: Some(ResultFilter::new(redact_secrets)),
        ..TurnOptions::default()
    };
    run_turn(&mut host, &registry, context, &options, &mut |_| {}).await?;
    let recording = locked(&recorded).clone();
    Ok(recording)
}

async fn run_task<I: Send + 'static>(
    task: &EvalTask,
    registry: &ToolRegistry<I>,
    base_prompt: &str,
    variant: &Variant,
    model: &mut dyn LiveModel,
) -> Run {
    let (mut registry, world) = replay_tools(registry, task.recording.clone(), task.loose);
    for (tool, description) in &variant.descriptions {
        registry.describe(tool, description.clone());
    }
    if let Some(dialect) = &variant.dialect {
        registry.set_dialect(dialect.clone());
    }
    let skills = variant.skills.clone().unwrap_or_default();
    let prompt = variant.system_prompt.as_deref().unwrap_or(base_prompt);
    let calling = model.calling();
    let mut system = crate::compose_system_prompt(prompt, &registry, calling, &skills);
    if !variant.lessons.is_empty() {
        system.push_str("\n\nLessons:\n- ");
        system.push_str(&variant.lessons.join("\n- "));
    }
    let mut host = EvalHost::new(model, system, &registry, &task.prompt);
    let options = TurnOptions {
        max_steps: task.budget.max_steps,
        ..TurnOptions::default()
    };
    let context = ToolContext::new(&skills);
    let mut changed: Vec<String> = Vec::new();
    let mut signals: Vec<TurnSignal> = Vec::new();
    let end = run_turn(
        &mut host,
        &registry,
        &context,
        &options,
        &mut |event| match event {
            TurnEvent::FileChanged(change) if !changed.contains(&change.path) => {
                changed.push(change.path);
            }
            TurnEvent::Call(report) => signals.extend(TurnSignal::of_call(&report)),
            _ => {}
        },
    )
    .await;
    let calls = signals.iter().filter(|signal| signal.is_outcome()).count();
    let weighted: f64 = signals.iter().map(TurnSignal::friction_weight).sum();
    let mut run = Run {
        task: task.name.clone(),
        passed: false,
        steps: host.steps,
        tokens: host.tokens,
        divergences: world.divergences(),
        friction: if calls == 0 {
            0.0
        } else {
            weighted / calls as f64
        },
        error: None,
    };
    match end {
        Ok(TurnEnd::Answer(answer)) => {
            let mut expected = task.grader.changed.clone();
            expected.sort();
            changed.sort();
            run.passed = run.tokens <= task.budget.max_tokens
                && expected == changed
                && task.grader.answer.iter().all(|check| check.holds(&answer));
        }
        Ok(_) => {}
        Err(error) => run.error = Some(error),
    }
    run
}

/// The conversation of one evaluated run.
struct EvalHost<'a> {
    model: &'a mut dyn LiveModel,
    system: String,
    specs: Vec<ToolSpec>,
    dialect: Dialect,
    messages: Vec<Message>,
    usage: Option<TokenUsage>,
    steps: u32,
    tokens: u64,
}

impl<'a> EvalHost<'a> {
    fn new<I>(
        model: &'a mut dyn LiveModel,
        system: String,
        registry: &ToolRegistry<I>,
        prompt: &str,
    ) -> Self {
        Self {
            specs: registry.specs_for(model.calling()),
            dialect: registry.dialect().clone(),
            system,
            model,
            messages: vec![Message::User(prompt.to_owned())],
            usage: None,
            steps: 0,
            tokens: 0,
        }
    }
}

#[async_trait]
impl TurnHost for EvalHost<'_> {
    type Error = String;

    async fn generate(&mut self, _: &mut dyn ReplySink) -> Result<ModelReply, String> {
        let messages = self.dialect.present(&self.messages);
        let (reply, usage) = self
            .model
            .reply(&self.system, &self.specs, &messages)
            .await?;
        self.steps += 1;
        // About four characters a token, when the endpoint does not count.
        self.tokens += usage.map_or_else(
            || {
                let sent = self.system.len()
                    + messages
                        .iter()
                        .map(|message| format!("{message:?}").len())
                        .sum::<usize>();
                (sent + reply.text.len()) as u64 / 4
            },
            |usage| usage.input + usage.output,
        );
        self.usage = usage;
        Ok(reply)
    }

    fn calling(&self) -> ToolCalling {
        self.model.calling()
    }

    fn push_assistant(
        &mut self,
        text: &str,
        calls: &[ToolCallRecord],
        reasoning: Option<Reasoning>,
    ) {
        self.messages.push(Message::Assistant {
            text: text.to_owned(),
            calls: calls.to_vec(),
            reasoning,
        });
    }

    fn push_result(&mut self, call: &ToolCallRecord, text: &str) {
        self.messages.push(Message::ToolResult {
            call_id: call.id.clone(),
            name: call.name.clone(),
            text: text.to_owned(),
            images: Vec::new(),
        });
    }

    fn push_note(&mut self, text: &str) {
        self.messages.push(Message::Note(text.to_owned()));
    }

    fn is_cancelled(&self) -> bool {
        false
    }

    fn take_usage(&mut self) -> Option<TokenUsage> {
        self.usage.take()
    }
}

#[cfg(test)]
mod tests;
