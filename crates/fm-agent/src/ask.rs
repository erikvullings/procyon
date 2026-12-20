//! `ask_person` (task 0472): the model asks the person a clarifying question, with up to four
//! options to choose from, instead of guessing or ending the turn with a question in prose. The
//! tool stops the turn with a [`Question`]; the host shows it and the person's answer is their
//! next message, which the model reads as the answer to this call.

use async_trait::async_trait;
use schemars::JsonSchema;
use serde::Deserialize;

use crate::tool::{ToolContext, ToolEffect, ToolOutcome, TypedTool};

/// Most options a question offers.
pub const MAX_QUESTION_OPTIONS: usize = 4;
/// Longest question, in characters.
const MAX_QUESTION_CHARS: usize = 600;
/// Longest option, in characters.
const MAX_OPTION_CHARS: usize = 120;

/// What the model asks: the interrupt of `ask_person`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// The question, trimmed.
    pub text: String,
    /// The choices; empty for an open question. The person may always answer in their own words.
    pub options: Vec<String>,
}

impl Question {
    /// The question as plain text, for a host that shows no buttons: the text, then the options
    /// numbered so the person can answer with a number.
    #[must_use]
    pub fn as_prose(&self) -> String {
        let mut prose = self.text.clone();
        if !self.options.is_empty() {
            prose.push('\n');
            for (index, option) in self.options.iter().enumerate() {
                prose.push_str(&format!("\n{}. {option}", index + 1));
            }
            prose.push_str("\n\nAnswer with a number, or in your own words.");
        }
        prose
    }

    /// What the model reads as this call's result once the question is shown.
    #[must_use]
    pub fn result_text(&self) -> String {
        "The question was shown to the person. Their answer is their next message; stop and wait \
         for it."
            .to_owned()
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub(crate) struct AskPersonArgs {
    /// The question, one or two sentences.
    question: String,
    /// Up to four short choices. Omit for an open question.
    options: Option<Vec<String>>,
}

/// Asks the person a question; the host does the asking.
pub(crate) struct AskPerson;

#[async_trait]
impl<I: From<Question> + Send + 'static> TypedTool<I> for AskPerson {
    type Args = AskPersonArgs;

    fn name(&self) -> &'static str {
        "ask_person"
    }

    fn description(&self) -> &'static str {
        "Asks the person a clarifying question when the request is ambiguous and a wrong guess \
         would cost them more than asking: which of several files, which approach, whether to \
         proceed with something large. Send question and, when the answer is a choice, up to four \
         options. The turn stops; the person's answer is their next message. Do not use it for \
         what you can find out with your other tools, nor for approvals the tools already ask for."
    }

    fn effect(&self) -> ToolEffect {
        ToolEffect::ReadOnly
    }

    fn class(&self) -> crate::policy::ToolClass {
        // Asking changes nothing, so no permission rule gates it.
        crate::policy::ToolClass::Read
    }

    async fn run_typed(&self, _: &ToolContext<'_>, args: AskPersonArgs) -> ToolOutcome<I> {
        let step = "Ask the person";
        let text: String = args
            .question
            .trim()
            .chars()
            .take(MAX_QUESTION_CHARS)
            .collect();
        if text.is_empty() {
            return ToolOutcome::error(step, "give `question`: what you need to know.");
        }
        let options: Vec<String> = args
            .options
            .unwrap_or_default()
            .iter()
            .map(|option| {
                option
                    .trim()
                    .chars()
                    .take(MAX_OPTION_CHARS)
                    .collect::<String>()
            })
            .filter(|option| !option.is_empty())
            .collect();
        if options.len() > MAX_QUESTION_OPTIONS {
            return ToolOutcome::error(
                step,
                format!(
                    "offer at most {MAX_QUESTION_OPTIONS} options; the person can always answer in their own words."
                ),
            );
        }
        ToolOutcome::Interrupt(I::from(Question { text, options }))
    }
}

#[cfg(test)]
mod tests;
