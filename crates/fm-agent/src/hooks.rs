//! Lifecycle hooks around the turn loop (task 0394): code of the host or of a plugin that sees a
//! call before it runs (and may refuse or change it), sees its result (and may annotate it), sees
//! the person's prompt (and may add a note for the model) and sees how the turn ended.
//!
//! A hook is bounded by [`TurnOptions::hook_timeout`](crate::TurnOptions) and isolated: one that
//! fails, panics or takes too long is reported to the person as a step line and counts as "no
//! opinion", so a broken hook never stops the agent. Every decision a hook makes is shown too
//! ([`TurnEvent::Hook`](crate::TurnEvent)).

use std::fmt::Debug;

use async_trait::async_trait;
use serde_json::Value;

/// The call a hook is asked about.
#[derive(Debug, Clone, Copy)]
pub struct HookCall<'a> {
    /// The tool's name as the model knows it.
    pub tool: &'a str,
    /// The arguments the model sent (after earlier hooks changed them).
    pub arguments: &'a Value,
}

/// What a hook decides before a call runs.
#[derive(Debug, Clone, PartialEq)]
pub enum BeforeTool {
    /// No objection.
    Proceed,
    /// The call does not run; the model gets the reason as the result.
    Deny(String),
    /// The call runs with these arguments instead. They go through the same path and footprint
    /// checks as the model's own.
    Modify(Value),
}

/// What a hook decides about a call's result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AfterTool {
    /// Leave the result as it is.
    Keep,
    /// Append this note to the result the model sees.
    Annotate(String),
}

/// What a hook decides about the person's prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnPrompt {
    /// Nothing to add.
    Continue,
    /// Tell the model this before it starts.
    Note(String),
}

/// How a turn ended, for [`Hook::on_turn_end`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TurnEndInfo<'a> {
    /// `answer`, `empty_reply`, `cancelled`, `step_limit`, `loop_stopped` or `interrupted`; a
    /// structured turn (task 0368) also ends in `structured_answer` or `invalid_answer`.
    pub kind: &'static str,
    /// The final answer, for `answer`.
    pub answer: Option<&'a str>,
}

/// A failure of a hook, worded for the person.
pub type HookError = String;

/// One hook. Every method has a neutral default, so a hook implements only what it cares about.
#[async_trait]
pub trait Hook: Send + Sync + Debug {
    /// How the hook is named in the steps the person sees.
    fn name(&self) -> &str;

    /// Before a call runs.
    async fn before_tool(&self, _call: HookCall<'_>) -> Result<BeforeTool, HookError> {
        Ok(BeforeTool::Proceed)
    }

    /// After a call produced `result`, before it is bounded and filtered for the model.
    async fn after_tool(&self, _call: HookCall<'_>, _result: &str) -> Result<AfterTool, HookError> {
        Ok(AfterTool::Keep)
    }

    /// When the turn starts, with the person's prompt (see
    /// [`TurnOptions::prompt`](crate::TurnOptions)).
    async fn on_prompt(&self, _prompt: &str) -> Result<OnPrompt, HookError> {
        Ok(OnPrompt::Continue)
    }

    /// When the turn has ended; nothing it returns changes the end.
    async fn on_turn_end(&self, _end: TurnEndInfo<'_>) -> Result<(), HookError> {
        Ok(())
    }
}
