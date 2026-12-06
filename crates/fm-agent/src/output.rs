//! Structured final answers (task 0368): a turn that must end with a value of a given type. The
//! type's schema becomes a synthetic tool the model calls to finish; an answer in plain text is
//! read as JSON when it is a bare object or one inside a fenced block. The loop validates what
//! arrives and asks again, a bounded number of times, when it does not fit.

use std::borrow::Cow;

use async_trait::async_trait;
use schemars::JsonSchema;
use serde_json::Value;

use crate::registry::{ToolRegistry, arguments_hint};
use crate::tool::{AgentTool, ToolContext, ToolOutcome, schema_for};

/// The name the model calls to finish a turn.
pub const DEFAULT_OUTPUT_TOOL: &str = "final_answer";

/// Why an output tool could not be registered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a tool with the name of the final answer tool is already registered")]
pub struct OutputNameTaken;

/// The registered output tool of one turn: its name and the schema of what it takes.
#[derive(Debug, Clone)]
pub struct OutputHandle {
    pub(crate) name: &'static str,
    pub(crate) schema: Value,
}

impl OutputHandle {
    /// The name the model calls to finish.
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Text for the system prompt: how to finish, and the schema for an answer written as plain
    /// text (endpoints that do not call tools natively).
    pub fn prompt(&self) -> String {
        format!(
            "\nFinish by calling {} with the answer ({}). If you cannot call tools, answer with \
             only a JSON object that fits this schema, bare or in a fenced block:\n{}",
            self.name,
            arguments_hint(&self.schema),
            self.schema
        )
    }
}

/// The tool that carries the final answer. The loop reads its calls itself; running it as an
/// ordinary tool is an error the model sees.
struct OutputTool {
    name: &'static str,
    schema: Value,
}

#[async_trait]
impl<I: Send + 'static> AgentTool<I> for OutputTool {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed(self.name)
    }

    fn description(&self) -> Cow<'static, str> {
        Cow::Borrowed(
            "Gives the final answer. Call it once, when the work is done, with every required field.",
        )
    }

    fn input_schema(&self) -> Value {
        self.schema.clone()
    }

    fn class(&self) -> crate::policy::ToolClass {
        crate::policy::ToolClass::Read
    }

    async fn run(&self, _ctx: &ToolContext<'_>, _args: Value) -> ToolOutcome<I> {
        ToolOutcome::error("Final answer", "the final answer is read by the turn loop.")
    }
}

impl<I: Send + 'static> ToolRegistry<I> {
    /// Registers the tool a turn ends with, taking `T`'s schema, as [`DEFAULT_OUTPUT_TOOL`]. The
    /// tool is listed to the model like any other, for text and native endpoints alike.
    ///
    /// # Errors
    ///
    /// [`OutputNameTaken`] when a tool already has that name; a host that needs both can name the
    /// new one with [`register_output_as`](Self::register_output_as).
    pub fn register_output<T: JsonSchema>(&mut self) -> Result<OutputHandle, OutputNameTaken> {
        self.register_output_as::<T>(DEFAULT_OUTPUT_TOOL)
    }

    /// [`register_output`](Self::register_output) under a name of the host's choosing.
    ///
    /// # Errors
    ///
    /// [`OutputNameTaken`] when a tool already has `name`.
    pub fn register_output_as<T: JsonSchema>(
        &mut self,
        name: &'static str,
    ) -> Result<OutputHandle, OutputNameTaken> {
        if self.contains(name) {
            return Err(OutputNameTaken);
        }
        let schema = schema_for::<T>();
        self.register(OutputTool {
            name,
            schema: schema.clone(),
        });
        Ok(OutputHandle { name, schema })
    }
}

/// The JSON object in a plain-text answer: the whole text, or the contents of a fenced block.
pub fn extract_json_object(text: &str) -> Option<Value> {
    let bare = text.trim();
    let candidate = if bare.starts_with('{') {
        bare.to_owned()
    } else {
        let start = bare.find("```")?;
        let after = &bare[start + 3..];
        // The fence may name a language on its first line.
        let body = after.split_once('\n').map_or(after, |(_, rest)| rest);
        body.split("```").next()?.trim().to_owned()
    };
    serde_json::from_str::<Value>(&candidate)
        .ok()
        .filter(Value::is_object)
}

#[cfg(test)]
mod tests;
