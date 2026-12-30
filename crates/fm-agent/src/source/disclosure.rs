//! Progressive disclosure of source tools (task 0470): three MCP servers can offer fifty tools and
//! thousands of prompt tokens, and a model chooses worse among many. Above a threshold the source
//! tools stay out of the prompt; `tool_search` finds them by name and description, and `load_tools`
//! shows their arguments and keeps them in the prompt of later requests. A hidden tool is still
//! registered, so a call to it works at once, and it keeps every permission rule and approval:
//! loading is not allowing.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

use crate::policy::ToolClass;
use crate::text::truncate_to_bytes;
use crate::tool::{ToolContext, ToolEffect, ToolOutcome, TypedTool};

/// Most matches `tool_search` lists.
const MAX_MATCHES: usize = 10;
/// Most tools one `load_tools` call loads.
const MAX_LOAD: usize = 8;
/// Longest description line in a search result, in bytes.
const SEARCH_LINE_BYTES: usize = 140;
/// Longest argument schema `load_tools` prints per tool, in bytes.
const SCHEMA_BYTES: usize = 1500;

/// The source tools a conversation has loaded; they stay in its prompt. The host keeps one per
/// conversation and may restore it from what it stored.
#[derive(Debug, Clone, Default)]
pub struct LoadedTools(Arc<Mutex<BTreeSet<String>>>);

impl LoadedTools {
    /// A set that already holds `names`.
    pub fn with(names: impl IntoIterator<Item = String>) -> Self {
        Self(Arc::new(Mutex::new(names.into_iter().collect())))
    }

    fn set(&self) -> std::sync::MutexGuard<'_, BTreeSet<String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The loaded tool names, sorted.
    pub fn names(&self) -> Vec<String> {
        self.set().iter().cloned().collect()
    }

    pub(crate) fn contains(&self, name: &str) -> bool {
        self.set().contains(name)
    }

    /// Keeps `name` in the prompt.
    pub fn load(&self, name: &str) {
        self.set().insert(name.to_owned());
    }
}

/// When to hide source tools, and what the conversation has loaded.
#[derive(Debug, Clone)]
pub struct Disclosure {
    /// Source tools above which they are hidden; 0 never hides.
    pub threshold: usize,
    /// The tools loaded so far.
    pub loaded: LoadedTools,
}

/// A hidden source tool, as the search sees it.
#[derive(Debug, Clone)]
pub(crate) struct Hidden {
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) schema: Value,
}

/// How well `query` matches a tool: name hits count more than description hits.
fn score(query: &[String], tool: &Hidden) -> usize {
    let name = tool.name.to_lowercase();
    let description = tool.description.to_lowercase();
    query
        .iter()
        .map(|word| {
            if name.contains(word.as_str()) {
                3
            } else {
                usize::from(description.contains(word.as_str()))
            }
        })
        .sum()
}

fn words(query: &str) -> Vec<String> {
    query
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.chars().count() > 1)
        .map(str::to_owned)
        .collect()
}

fn first_line(text: &str) -> &str {
    truncate_to_bytes(
        text.lines().next().unwrap_or_default().trim(),
        SEARCH_LINE_BYTES,
    )
}

/// Arguments of `tool_search`.
#[derive(Debug, Deserialize, JsonSchema)]
pub(crate) struct ToolSearchArgs {
    /// Words that describe what you need, such as "create issue" or "calendar events".
    query: String,
}

/// `tool_search`: finds hidden source tools.
pub(crate) struct ToolSearch {
    pub(crate) catalogue: Arc<Vec<Hidden>>,
    pub(crate) loaded: LoadedTools,
}

#[async_trait]
impl<I: Send + 'static> TypedTool<I> for ToolSearch {
    type Args = ToolSearchArgs;

    fn name(&self) -> &'static str {
        "tool_search"
    }

    fn description(&self) -> &'static str {
        "Many more tools exist than are listed here, from connected servers. Searches them by \
         name and description and returns up to 10 matches as `name — description`. Then call \
         load_tools with the names you want to use."
    }

    fn effect(&self) -> ToolEffect {
        ToolEffect::ReadOnly
    }

    fn class(&self) -> ToolClass {
        ToolClass::Read
    }

    async fn run_typed(&self, _ctx: &ToolContext<'_>, args: ToolSearchArgs) -> ToolOutcome<I> {
        let query = words(&args.query);
        let mut found: Vec<(usize, &Hidden)> = self
            .catalogue
            .iter()
            .map(|tool| (score(&query, tool), tool))
            .filter(|(score, _)| *score > 0)
            .collect();
        found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
        found.truncate(MAX_MATCHES);
        let step = format!("Searched tools for {}", args.query.trim());
        if found.is_empty() {
            return ToolOutcome::output(
                step,
                format!(
                    "No tool matches that. {} tools are available; try other words.",
                    self.catalogue.len()
                ),
            );
        }
        let lines: Vec<String> = found
            .iter()
            .map(|(_, tool)| {
                let loaded = if self.loaded.contains(&tool.name) {
                    " (loaded)"
                } else {
                    ""
                };
                format!("{} — {}{loaded}", tool.name, first_line(&tool.description))
            })
            .collect();
        ToolOutcome::output(step, lines.join("\n"))
    }
}

/// Arguments of `load_tools`.
#[derive(Debug, Deserialize, JsonSchema)]
pub(crate) struct LoadToolsArgs {
    /// Names of tools that tool_search found.
    names: Vec<String>,
}

/// `load_tools`: shows the arguments of hidden tools and keeps them in the prompt.
pub(crate) struct LoadTools {
    pub(crate) catalogue: Arc<Vec<Hidden>>,
    pub(crate) loaded: LoadedTools,
}

#[async_trait]
impl<I: Send + 'static> TypedTool<I> for LoadTools {
    type Args = LoadToolsArgs;

    fn name(&self) -> &'static str {
        "load_tools"
    }

    fn description(&self) -> &'static str {
        "Loads tools that tool_search found: returns their arguments, and you can call them \
         right away. Loading does not allow anything; each call is still approved as usual. At \
         most 8 names per call."
    }

    fn effect(&self) -> ToolEffect {
        ToolEffect::ReadOnly
    }

    fn class(&self) -> ToolClass {
        ToolClass::Read
    }

    async fn run_typed(&self, _ctx: &ToolContext<'_>, args: LoadToolsArgs) -> ToolOutcome<I> {
        let mut text = Vec::new();
        let mut unknown = Vec::new();
        for name in args.names.iter().take(MAX_LOAD) {
            let name = name.trim();
            match self.catalogue.iter().find(|tool| tool.name == name) {
                Some(tool) => {
                    self.loaded.load(&tool.name);
                    let schema = tool.schema.to_string();
                    text.push(format!(
                        "{}: {}\nArguments: {}",
                        tool.name,
                        tool.description.trim(),
                        truncate_to_bytes(&schema, SCHEMA_BYTES)
                    ));
                }
                None => unknown.push(name.to_owned()),
            }
        }
        if args.names.len() > MAX_LOAD {
            text.push(format!("Only the first {MAX_LOAD} names were loaded."));
        }
        if !unknown.is_empty() {
            text.push(format!(
                "No such tool: {}. Use tool_search for the exact names.",
                unknown.join(", ")
            ));
        }
        if text.is_empty() {
            text.push("Give the names of tools to load.".to_owned());
        }
        ToolOutcome::output("Loaded tools", text.join("\n\n"))
    }
}
