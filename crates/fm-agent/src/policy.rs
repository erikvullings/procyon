//! What the agent may do without asking (task 0391): a mode and ordered rules, decided before every
//! call.
//!
//! Every call gets one [`Verdict`]:
//!
//! - [`Deny`](Verdict::Deny): the call does not run; the model gets the reason.
//! - [`Allow`](Verdict::Allow): the call runs *approved*: tools that would ask the person (file
//!   changes, tools from outside the app) skip the question ([`ToolContext::approved`]).
//! - [`Ask`](Verdict::Ask): tools that ask the person themselves do so; any other tool asks through
//!   the host's [`PermissionGate`], and does not run when the host has none.
//!
//! Rules match a tool name and, optionally, the call's *subjects* (its paths, its command line,
//! its URL; see [`AgentTool::subjects`]). A matching `deny` rule wins over `ask`, `ask` over
//! `allow`, and a rule over the [`PermissionMode`]'s default for the tool's [`ToolClass`].
//!
//! [`ToolContext::approved`]: crate::ToolContext::approved
//! [`AgentTool::subjects`]: crate::AgentTool::subjects

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::tool::{ToolContext, ToolEffect};

/// How much the agent may do without asking, before rules.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    /// Read-only: looking things up runs; changing files and running commands are refused. Tools
    /// from outside the app run only when read-only, after the usual approval.
    Plan,
    /// Looking things up runs; everything else asks the person.
    #[default]
    Ask,
    /// Also changes files in the working folder without asking.
    AcceptEdits,
    /// Runs everything without asking, except tools from outside the app, which are code the
    /// person did not write.
    Auto,
}

/// What a rule, or the mode, decides for a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    /// Runs without asking.
    Allow,
    /// Asks the person.
    Ask,
    /// Does not run.
    Deny,
}

/// What kind of thing a tool does, which the mode's default is chosen by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToolClass {
    /// Looks things up, or drafts something the person reviews.
    Read,
    /// Changes files in the working folder.
    Edit,
    /// Runs commands or does anything else with effects outside the folder.
    Execute,
    /// A tool from outside the app (an MCP server).
    External,
}

impl ToolClass {
    /// The class of a tool that declares none: read-only tools read, all others execute.
    pub fn for_effect(effect: ToolEffect) -> Self {
        match effect {
            ToolEffect::ReadOnly => Self::Read,
            ToolEffect::Exclusive => Self::Execute,
        }
    }
}

/// One rule: a tool name pattern, an optional subject pattern, and what it decides.
///
/// Patterns are globs where `*` matches any run of characters (slashes included) and `?` one
/// character; anything else matches itself. `tool: "*"` matches every tool.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PermissionRule {
    /// The tool names the rule covers (`edit_file`, `github__*`, `*`).
    pub tool: String,
    /// The subjects the rule covers (`*.env`, `src/*`, `git status*`); `None` covers every call of
    /// the tool. A call with several subjects matches when any of them does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    /// What the rule decides.
    pub permission: Permission,
}

impl PermissionRule {
    /// Whether the rule covers a call of `tool` with `subjects`.
    pub fn matches(&self, tool: &str, subjects: &[String]) -> bool {
        glob_matches(self.tool.trim(), tool)
            && match self.pattern.as_deref().map(str::trim) {
                None | Some("") => true,
                Some(pattern) => subjects
                    .iter()
                    .any(|subject| glob_matches(pattern, subject)),
            }
    }

    /// The rule as the model reads it in a refusal.
    fn describe(&self) -> String {
        match self.pattern.as_deref().map(str::trim) {
            None | Some("") => format!("rule for {}", self.tool),
            Some(pattern) => format!("rule for {} on {pattern}", self.tool),
        }
    }
}

/// A mode and rules: the whole policy of one request.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Policy {
    /// The default for calls no rule covers.
    pub mode: PermissionMode,
    /// The rules; order does not matter, `deny` wins over `ask` over `allow`.
    #[serde(default)]
    pub rules: Vec<PermissionRule>,
}

/// What the policy decided for one call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Runs approved.
    Allow,
    /// Asks the person.
    Ask,
    /// Does not run, for the reason given (worded for the model).
    Deny(String),
}

/// What the policy looks at in a call.
#[derive(Debug, Clone, Copy)]
pub struct CallFacts<'a> {
    /// The tool's name.
    pub tool: &'a str,
    /// The tool's class.
    pub class: ToolClass,
    /// Whether the tool is read-only.
    pub effect: ToolEffect,
    /// The call's subjects: paths, command line, URL.
    pub subjects: &'a [String],
}

impl Policy {
    /// A policy with `mode` and no rules.
    pub fn with_mode(mode: PermissionMode) -> Self {
        Self {
            mode,
            rules: Vec::new(),
        }
    }

    /// The verdict for one call.
    pub fn decide(&self, call: CallFacts<'_>) -> Verdict {
        let matching = |permission| {
            self.rules.iter().find(|rule| {
                rule.permission == permission && rule.matches(call.tool, call.subjects)
            })
        };
        if let Some(rule) = matching(Permission::Deny) {
            return Verdict::Deny(format!(
                "the person's permission settings do not allow this ({})",
                rule.describe()
            ));
        }
        if matching(Permission::Ask).is_some() {
            return Verdict::Ask;
        }
        if matching(Permission::Allow).is_some() {
            return Verdict::Allow;
        }
        self.mode_default(call)
    }

    fn mode_default(&self, call: CallFacts<'_>) -> Verdict {
        use PermissionMode::{AcceptEdits, Ask, Auto, Plan};
        use ToolClass::{Edit, Execute, External, Read};
        match (self.mode, call.class) {
            (_, Read) | (AcceptEdits | Auto, Edit) | (Auto, Execute) => Verdict::Allow,
            (Plan, External) if call.effect == ToolEffect::ReadOnly => Verdict::Ask,
            (Plan, _) => Verdict::Deny(
                "plan mode is read-only: describe the change in your answer instead".to_owned(),
            ),
            (Ask | AcceptEdits, Execute) | (Ask, Edit) | (_, External) => Verdict::Ask,
        }
    }
}

/// A call the policy wants the person to approve, for a tool that does not ask by itself.
#[derive(Debug, Clone, Copy)]
pub struct PermissionRequest<'a> {
    /// The tool's name.
    pub tool: &'a str,
    /// The call's subjects.
    pub subjects: &'a [String],
    /// The arguments the model sent.
    pub arguments: &'a Value,
}

/// The host's way to ask the person whether a call may run.
#[async_trait]
pub trait PermissionGate: Send + Sync {
    /// Whether the call may run.
    async fn allow(&self, ctx: &ToolContext<'_>, request: PermissionRequest<'_>) -> bool;
}

/// Whether `text` matches the glob `pattern` (`*` any run, `?` one character).
pub fn glob_matches(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let (mut p, mut t) = (0, 0);
    // Where the last `*` was, and the text position it is retried from.
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, t));
                p += 1;
            }
            Some(&c) if c == '?' || c == text[t] => {
                p += 1;
                t += 1;
            }
            _ => match star {
                Some((star_p, star_t)) => {
                    p = star_p + 1;
                    t = star_t + 1;
                    star = Some((star_p, star_t + 1));
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

#[cfg(test)]
mod tests;
