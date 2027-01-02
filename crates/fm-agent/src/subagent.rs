//! Sub-agents (task 0395): the `task` tool hands a self-contained job to a nested turn with its own
//! conversation, a restricted set of read-only tools and a step budget, and gives the parent
//! only the final answer. The parent's conversation does not fill with the nested tool results.
//!
//! The host provides [`SubAgents`] (its model, its restricted registry, its cancellation) on the
//! [`ToolContext`](crate::ToolContext); without it the tool tells the model it is not available.

use async_trait::async_trait;
use schemars::JsonSchema;
use serde::Deserialize;

use crate::ToolCalling;
use crate::compact::TurnCompaction;
use crate::dialect::Dialect;
use crate::message::{Message, ToolCallRecord};
use crate::registry::{ToolRegistry, ToolSpec, compose_system_prompt};
use crate::reply::{ModelReply, Reasoning};
use crate::skills::SkillCatalogue;
use crate::tool::{ToolContext, ToolEffect, ToolOutcome, TypedTool};
use crate::turn::{
    CompactReason, Compacted, ReplySink, TurnEnd, TurnEvent, TurnHost, TurnOptions, run_turn,
};

/// What the host gives the `task` tool to run a nested turn.
#[async_trait]
pub trait SubAgents: Send + Sync {
    /// How the model calls tools.
    fn calling(&self) -> ToolCalling;
    /// The most steps a sub-agent may take, whatever it asks for.
    fn max_steps(&self) -> usize {
        24
    }
    /// The instructions every sub-agent starts with, ahead of the tool section.
    fn system(&self) -> String;
    /// The tools of a sub-agent: a restricted, read-only registry, built for each run. It must
    /// not contain `task`, so sub-agents do not start sub-agents.
    fn registry(&self) -> ToolRegistry<()>;
    /// Bounds and filters for the nested turn (profile, result filter); the loop sets the step
    /// budget, and the policy and hooks stay off.
    fn turn_options(&self) -> TurnOptions {
        TurnOptions::default()
    }
    /// What a sub-agent works with, from what is left of the parent's context once everything
    /// that changes things or asks the person is taken away. A host whose sub-agents may change
    /// files gives them their own file, change and command capabilities here; the default adds
    /// nothing, so they only read.
    fn workplace<'a>(&'a self, ctx: ToolContext<'a>) -> ToolContext<'a> {
        ctx
    }
    /// Makes room in a sub-agent's conversation: what [`TurnHost::compact`] is asked, usually
    /// answered with [`compact_turn`](crate::compact::compact_turn). By default nothing is done,
    /// so a long job grows until the endpoint refuses it.
    async fn compact(
        &self,
        _messages: &[Message],
        _reason: CompactReason,
    ) -> Option<TurnCompaction> {
        None
    }
    /// Whether the person stopped the request, which stops every sub-agent.
    fn is_cancelled(&self) -> bool;
    /// The model's next reply to `messages` under `system`, with `tools` for a native endpoint.
    async fn generate(
        &self,
        system: &str,
        messages: &[Message],
        tools: &[ToolSpec],
    ) -> Result<ModelReply, String>;
}

/// The conversation of one sub-agent, driven by the same loop as the parent.
struct Nested<'a> {
    agents: &'a dyn SubAgents,
    system: String,
    tools: Vec<ToolSpec>,
    dialect: Dialect,
    messages: Vec<Message>,
}

#[async_trait]
impl TurnHost for Nested<'_> {
    type Error = String;

    async fn generate(&mut self, _sink: &mut dyn ReplySink) -> Result<ModelReply, String> {
        self.agents
            .generate(
                &self.system,
                &self.dialect.present(&self.messages),
                &self.tools,
            )
            .await
    }

    fn calling(&self) -> ToolCalling {
        self.agents.calling()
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
        self.messages.push(Message::result(call, text));
    }

    fn push_note(&mut self, text: &str) {
        self.messages.push(Message::Note(text.to_owned()));
    }

    async fn compact(&mut self, reason: CompactReason) -> Result<Option<Compacted>, String> {
        let Some(done) = self.agents.compact(&self.messages, reason).await else {
            return Ok(None);
        };
        let compacted = done.compacted;
        done.apply(&mut self.messages);
        Ok(Some(compacted))
    }

    fn is_cancelled(&self) -> bool {
        self.agents.is_cancelled()
    }
}

/// Arguments of `task`.
#[derive(Debug, Deserialize, JsonSchema)]
pub(crate) struct TaskArgs {
    /// A few words naming the job, shown to the person.
    description: String,
    /// The whole job: the sub-agent sees nothing of this conversation, so include every detail it
    /// needs (paths, names, what to report back).
    prompt: String,
    /// Most steps (rounds of tool calls) it may take; the host's limit applies.
    max_steps: Option<u32>,
}

/// Runs a self-contained job in a sub-agent and returns only its final answer.
pub(crate) struct Task;

const STEP: &str = "Sub-agent";

#[async_trait]
impl<I: Send + 'static> TypedTool<I> for Task {
    type Args = TaskArgs;

    fn name(&self) -> &'static str {
        "task"
    }

    fn description(&self) -> &'static str {
        "Hands a self-contained job (research across many files, a long search) to a sub-agent \
         with its own context and read-only file tools. It sees nothing of this conversation, so \
         give it the whole job in `prompt`; you get back only its final answer. Several `task` \
         calls in one reply run side by side."
    }

    /// Sub-agents only read, so they run beside other read-only calls.
    fn effect(&self) -> ToolEffect {
        ToolEffect::ReadOnly
    }

    async fn run_typed(&self, ctx: &ToolContext<'_>, args: TaskArgs) -> ToolOutcome<I> {
        let Some(agents) = ctx.sub_agents else {
            return ToolOutcome::error(STEP, "sub-agents are not available here.");
        };
        if args.prompt.trim().is_empty() {
            return ToolOutcome::error(STEP, "give the job in `prompt`.");
        }
        run_sub_agent(agents, ctx, &args.description, &args.prompt, args.max_steps).await
    }
}

/// Runs `prompt` as a sub-agent of `agents` and gives its final answer, with its steps under
/// `description` as the step line. What [`SubAgentsPack`](crate::SubAgentsPack)'s `task` does;
/// public for a host whose own tool picks which sub-agent gets the job.
pub async fn run_sub_agent<I: Send + 'static>(
    agents: &dyn SubAgents,
    ctx: &ToolContext<'_>,
    description: &str,
    prompt: &str,
    max_steps: Option<u32>,
) -> ToolOutcome<I> {
    let registry = agents.registry();
    let calling = agents.calling();
    let skills = SkillCatalogue::default();
    let system = compose_system_prompt(&agents.system(), &registry, calling, &skills);
    let mut host = Nested {
        agents,
        system,
        tools: registry.specs_for(calling),
        dialect: registry.dialect().clone(),
        messages: vec![Message::User(prompt.to_owned())],
    };
    // The sub-agent works with what the parent has, minus everything that changes things or
    // asks the person, and cannot start sub-agents; the host may then give it its own.
    let nested = agents.workplace(ToolContext {
        progress: None,
        approvals: None,
        changes: None,
        commands: None,
        source_gate: None,
        permission_gate: None,
        sub_agents: None,
        approved: false,
        ..*ctx
    });
    let mut options = agents.turn_options();
    options.max_steps = max_steps
        .map_or(agents.max_steps(), |steps| steps as usize)
        .clamp(1, agents.max_steps());
    options.hooks = Vec::new();
    let mut steps: Vec<String> = Vec::new();
    let mut changes = Vec::new();
    let end = run_turn(
        &mut host,
        &registry,
        &nested,
        &options,
        &mut |event| match event {
            TurnEvent::Step(step)
            | TurnEvent::Hook(step)
            | TurnEvent::ProcessEnded { step, .. } => {
                ctx.report(format!("{description}: {step}"));
                steps.push(step);
            }
            TurnEvent::FileChanged(change) => changes.push(change),
            _ => {}
        },
    )
    .await;
    let mut header = format!("{STEP}: {}", description.trim());
    for step in &steps {
        header.push_str("\n  ↳ ");
        header.push_str(step);
    }
    let mut outcome = match end {
        Ok(TurnEnd::Answer(answer)) => ToolOutcome::output(header, answer),
        Ok(TurnEnd::Cancelled) => ToolOutcome::error(header, "the person stopped the request."),
        Ok(TurnEnd::StepLimit) => ToolOutcome::error(
            header,
            "the sub-agent ran out of steps before it had an answer. Give it a narrower job.",
        ),
        Ok(TurnEnd::EmptyReply) => ToolOutcome::error(header, "the sub-agent gave no answer."),
        Ok(TurnEnd::CutOff) => ToolOutcome::error(
            header,
            "the sub-agent's reply was cut off at its output limit. Give it a narrower job.",
        ),
        Ok(TurnEnd::LoopStopped(note)) => ToolOutcome::error(header, note),
        Ok(TurnEnd::Interrupted { .. }) => ToolOutcome::error(
            header,
            "the sub-agent needed the person, which it cannot ask.",
        ),
        Err(problem) => ToolOutcome::error(header, format!("the sub-agent failed: {problem}")),
    };
    // What it changed counts as changed by this call, however it ended.
    if let ToolOutcome::Output(output) = &mut outcome {
        output.changes = changes;
    }
    outcome
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    use serde_json::json;

    use super::*;
    use crate::tool::{AgentTool, Typed};

    #[derive(Deserialize, JsonSchema)]
    struct Word {
        /// The word.
        word: String,
    }

    struct Upper;

    #[async_trait]
    impl TypedTool<()> for Upper {
        type Args = Word;
        fn name(&self) -> &'static str {
            "upper"
        }
        fn description(&self) -> &'static str {
            "Upper-cases."
        }
        fn effect(&self) -> ToolEffect {
            ToolEffect::ReadOnly
        }
        async fn run_typed(&self, _: &ToolContext<'_>, args: Word) -> ToolOutcome<()> {
            ToolOutcome::output("Upper-cased", args.word.to_uppercase())
        }
    }

    struct Fake {
        replies: Mutex<Vec<String>>,
        seen: Mutex<Vec<usize>>,
        stopped: AtomicBool,
    }

    impl Fake {
        fn new(replies: &[&str]) -> Self {
            Self {
                replies: Mutex::new(replies.iter().rev().map(|r| (*r).to_owned()).collect()),
                seen: Mutex::default(),
                stopped: AtomicBool::new(false),
            }
        }
    }

    #[async_trait]
    impl SubAgents for Fake {
        fn calling(&self) -> ToolCalling {
            ToolCalling::Text
        }
        fn max_steps(&self) -> usize {
            3
        }
        fn system(&self) -> String {
            "You are a sub-agent.".into()
        }
        fn registry(&self) -> ToolRegistry<()> {
            let mut registry = ToolRegistry::new();
            registry.register(Typed(Upper));
            registry
        }
        fn is_cancelled(&self) -> bool {
            self.stopped.load(Ordering::SeqCst)
        }
        async fn compact(&self, messages: &[Message], _: CompactReason) -> Option<TurnCompaction> {
            (messages.len() > 3).then(|| TurnCompaction {
                pin: 0,
                tail: vec![Message::Note("in short".into())],
                summarised: true,
                compacted: Compacted {
                    before: 2,
                    after: 1,
                },
            })
        }
        async fn generate(
            &self,
            system: &str,
            messages: &[Message],
            _: &[ToolSpec],
        ) -> Result<ModelReply, String> {
            assert!(system.contains("sub-agent") && system.contains("upper"));
            assert!(!system.contains("task:"));
            self.seen.lock().unwrap().push(messages.len());
            self.replies
                .lock()
                .unwrap()
                .pop()
                .map(ModelReply::text_only)
                .ok_or_else(|| "no more replies".to_owned())
        }
    }

    async fn run(fake: &Fake, args: serde_json::Value) -> ToolOutcome<()> {
        let skills = SkillCatalogue::default();
        let mut ctx = ToolContext::new(&skills);
        ctx.sub_agents = Some(fake);
        Typed(Task).run(&ctx, args).await
    }

    fn text(outcome: &ToolOutcome<()>) -> String {
        match outcome {
            ToolOutcome::Output(output) => format!("{}|{}", output.step, output.text),
            ToolOutcome::Interrupt(()) => "interrupt".into(),
        }
    }

    #[tokio::test]
    async fn only_the_final_answer_comes_back_and_the_steps_are_nested() {
        let fake = Fake::new(&[r#"TOOL {"tool":"upper","word":"abc"}"#, "The word is ABC."]);
        let outcome = run(
            &fake,
            json!({"description": "shout", "prompt": "Upper-case abc"}),
        )
        .await;
        let text = text(&outcome);
        assert!(
            text.starts_with("Sub-agent: shout\n  ↳ Upper-cased|"),
            "{text}"
        );
        assert!(text.ends_with("|The word is ABC."), "{text}");
        // The second reply saw the first exchange; the parent never did.
        assert_eq!(*fake.seen.lock().unwrap(), [1, 3]);
    }

    #[tokio::test]
    async fn the_step_budget_and_cancellation_end_a_sub_agent() {
        let call = r#"TOOL {"tool":"upper","word":"a"}"#;
        let looping = Fake::new(&[call; 8]);
        let outcome = run(
            &looping,
            json!({"description": "d", "prompt": "p", "max_steps": 99}),
        )
        .await;
        assert!(text(&outcome).contains("ran out of steps"));
        assert_eq!(looping.seen.lock().unwrap().len(), 3);

        let stopped = Fake::new(&["never"]);
        stopped.stopped.store(true, Ordering::SeqCst);
        let outcome = run(&stopped, json!({"description": "d", "prompt": "p"})).await;
        assert!(text(&outcome).contains("stopped the request"));
    }

    #[tokio::test]
    async fn a_long_job_is_summarised_by_the_host() {
        let call = r#"TOOL {"tool":"upper","word":"a"}"#;
        let fake = Fake::new(&[call, call, "done"]);
        run(&fake, json!({"description": "d", "prompt": "p"})).await;
        // The task and two exchanges became the task and a note.
        assert_eq!(*fake.seen.lock().unwrap(), [1, 3, 2]);
    }

    #[tokio::test]
    async fn without_sub_agents_the_model_is_told() {
        let skills = SkillCatalogue::default();
        let ctx = ToolContext::new(&skills);
        let outcome = Typed(Task)
            .run(&ctx, json!({"description": "d", "prompt": "p"}))
            .await;
        assert!(text(&outcome).contains("not available"));
    }
}
