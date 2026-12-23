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

use crate::command_effects::{CommandSite, is_one_command, is_open_ended, rule_refusal};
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
                    .any(|subject| matches_any_spelling(pattern, subject)),
            }
    }

    /// Whether an `allow` rule covers the whole call. Stricter than [`Self::matches`], which
    /// `deny` and `ask` use: a patterned rule must cover *every* subject, and a command line that
    /// is not one plain command (it chains, pipes, redirects, groups or substitutes, as the command
    /// classifier reads it) is never covered by a pattern (`git status*` must not
    /// allow `git status; rm -rf x`).
    fn allows(&self, call: CallFacts<'_>) -> bool {
        if !glob_matches(self.tool.trim(), call.tool) {
            return false;
        }
        match self.pattern.as_deref().map(str::trim) {
            None | Some("") => true,
            Some(pattern) => {
                !call.subjects.is_empty()
                    && call.subjects.iter().all(|subject| {
                        let named = if call.class == ToolClass::Execute {
                            subject.clone()
                        } else {
                            plain_subject(subject)
                        };
                        glob_matches(pattern, &named)
                            && !(call.class == ToolClass::Execute && !is_one_command(subject))
                    })
            }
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

/// Whether `pattern` covers `subject` as written, as the path it stands for (`./a//b/../c`), or
/// as a folder (`secrets/*` covers `secrets`), ignoring case where file names do. For `deny` and
/// `ask`, which must not be escaped by spelling.
fn matches_any_spelling(pattern: &str, subject: &str) -> bool {
    let plain = plain_subject(subject);
    let folder = format!("{plain}/");
    let fold = |text: &str| {
        if cfg!(any(target_os = "macos", windows)) {
            text.to_lowercase()
        } else {
            text.to_owned()
        }
    };
    let pattern = fold(pattern);
    [subject, &plain, &folder]
        .iter()
        .any(|spelling| glob_matches(&pattern, &fold(spelling)))
}

/// A path subject without `.`, `..` and doubled separators; a URL is left alone.
fn plain_subject(subject: &str) -> String {
    if subject.contains("://") {
        return subject.to_owned();
    }
    let slashed = if cfg!(windows) {
        subject.replace('\\', "/")
    } else {
        subject.to_owned()
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in slashed.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    let root = if slashed.starts_with('/') { "/" } else { "" };
    format!("{root}{}", parts.join("/"))
}

/// A mode and rules: the whole policy of one request.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Policy {
    /// The default for calls no rule covers.
    pub mode: PermissionMode,
    /// The rules; order does not matter, `deny` wins over `ask` over `allow`.
    #[serde(default)]
    pub rules: Vec<PermissionRule>,
    /// Commands that run in the operating-system sandbox and that the classifier finds harmless
    /// (nothing deleted, nothing written outside the working folder, no network, no other user)
    /// run without asking, in every mode but plan (task 0476).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sandboxed_auto: bool,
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
    /// Whether the host runs the call in its sandbox and finds it harmless there (task 0476).
    pub sandboxed: bool,
}

impl Policy {
    /// A policy with `mode` and no rules.
    pub fn with_mode(mode: PermissionMode) -> Self {
        Self {
            mode,
            rules: Vec::new(),
            sandboxed_auto: false,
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
        if self
            .rules
            .iter()
            .any(|rule| rule.permission == Permission::Allow && rule.allows(call))
        {
            return Verdict::Allow;
        }
        if self.sandboxed_auto
            && call.sandboxed
            && call.class == ToolClass::Execute
            && self.mode != PermissionMode::Plan
        {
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

/// File tools whose approvals generalise to a folder.
const FILE_TOOLS: &[&str] = &["edit_file", "multi_edit", "apply_patch", "write_file"];

/// The `allow` rule that would have covered an approved call, generalised so that the next
/// similar call needs no question (task 0409), or `None` when no safe generalisation exists:
///
/// - `exec`: the leading words (a command and its subcommand) up to the first flag or path
///   (`git status*`); never a line the command classifier refuses ([`rule_refusal`]: one that is
///   not a single plain command, is dangerous, runs as another user, deletes, writes outside the
///   working folder `site.cwd`, runs code it did not read, or cannot be read) and never a shell, an
///   interpreter, a wrapper or a destructive program ([`is_open_ended`]).
/// - file tools: the parent folder of the file (`src/features/*`); never the working folder
///   itself or anything outside it.
/// - every other tool (from an MCP server, a plugin): the tool name alone.
/// - `delete_file`, the name a host gives the approval of a deletion made by `apply_patch`: never,
///   so a deletion is asked every time and no rule is learned from it.
///
/// Nothing here writes a rule: the person accepts it.
pub fn generalize_call(
    tool: &str,
    subjects: &[String],
    site: &CommandSite,
) -> Option<PermissionRule> {
    let tool = tool.trim();
    if tool.is_empty() || tool.contains(['*', '?']) || tool == "delete_file" {
        return None;
    }
    let pattern = match tool {
        "exec" => Some(command_pattern(subjects.first()?, site)?),
        _ if FILE_TOOLS.contains(&tool) => Some(folder_pattern(subjects)?),
        _ => None,
    };
    Some(PermissionRule {
        tool: tool.to_owned(),
        pattern,
        permission: Permission::Allow,
    })
}

fn command_pattern(command: &str, site: &CommandSite) -> Option<String> {
    let command = command.trim();
    if command.is_empty() || rule_refusal(command, site).is_some() {
        return None;
    }
    let mut words = Vec::new();
    for word in command.split_whitespace() {
        let valueish = word.starts_with(['-', '~', '.', '/', '\'', '"'])
            || word.contains(['/', '\\', '=', '*', '?', '.'])
            || word.chars().nth(1) == Some(':');
        if valueish || words.len() == 2 {
            break;
        }
        words.push(word);
    }
    let first = words.first()?;
    if is_open_ended(first) {
        return None;
    }
    Some(format!("{}*", words.join(" ")))
}

fn folder_pattern(subjects: &[String]) -> Option<String> {
    let mut folder: Option<String> = None;
    for subject in subjects {
        let path = subject.trim().replace('\\', "/");
        let (parent, name) = path.rsplit_once('/')?;
        let outside = path.starts_with('/')
            || path
                .split('/')
                .any(|part| part == ".." || part == "." || part.is_empty())
            || path.chars().nth(1) == Some(':');
        if outside || parent.is_empty() || name.is_empty() {
            return None;
        }
        if folder.as_deref().is_some_and(|known| known != parent) {
            return None;
        }
        folder = Some(parent.to_owned());
    }
    folder.map(|folder| format!("{folder}/*"))
}

/// Whether `candidate` could cover a call that an existing `deny` or `ask` rule is there to stop.
/// Patterns are compared by their literal prefixes, which errs towards a conflict: a standing yes
/// must never reach past what the person restricted.
pub fn conflicts_with_rules(candidate: &PermissionRule, rules: &[PermissionRule]) -> bool {
    let wanted = candidate.pattern.as_deref().map(literal_prefix);
    rules
        .iter()
        .filter(|rule| matches!(rule.permission, Permission::Deny | Permission::Ask))
        .filter(|rule| glob_matches(rule.tool.trim(), &candidate.tool))
        .any(
            |rule| match (wanted, rule.pattern.as_deref().map(str::trim)) {
                (None, _) | (_, None | Some("")) => true,
                (Some(wanted), Some(restricted)) => {
                    let restricted = literal_prefix(restricted);
                    restricted.starts_with(wanted) || wanted.starts_with(restricted)
                }
            },
        )
}

/// The text of a pattern before its first wildcard.
fn literal_prefix(pattern: &str) -> &str {
    pattern
        .find(['*', '?'])
        .map_or(pattern, |end| &pattern[..end])
}

/// A stable name for a candidate rule, to count approvals under.
pub fn rule_key(rule: &PermissionRule) -> String {
    format!(
        "{}\u{1f}{}",
        rule.tool,
        rule.pattern.as_deref().unwrap_or("")
    )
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

#[cfg(test)]
mod spelling_tests {
    use super::*;

    fn rule(pattern: &str, permission: Permission) -> Policy {
        Policy {
            mode: PermissionMode::Ask,
            rules: vec![PermissionRule {
                tool: "*".to_owned(),
                pattern: Some(pattern.to_owned()),
                permission,
            }],
            sandboxed_auto: false,
        }
    }

    fn verdict(policy: &Policy, subject: &str) -> Verdict {
        policy.decide(CallFacts {
            tool: "edit_file",
            class: ToolClass::Edit,
            effect: ToolEffect::Exclusive,
            subjects: &[subject.to_owned()],
            sandboxed: false,
        })
    }

    #[test]
    fn a_path_rule_cannot_be_escaped_by_spelling() {
        let deny = rule("secrets/*", Permission::Deny);
        for subject in [
            "secrets/x",
            "./secrets/x",
            "src/../secrets//x",
            "secrets",
            "secrets/",
        ] {
            assert!(
                matches!(verdict(&deny, subject), Verdict::Deny(_)),
                "{subject}"
            );
        }
        if cfg!(any(target_os = "macos", windows)) {
            assert!(matches!(verdict(&deny, "Secrets/x"), Verdict::Deny(_)));
        }
        let allow = rule("src/*", Permission::Allow);
        assert_eq!(verdict(&allow, "./src/a.rs"), Verdict::Allow);
        assert_eq!(verdict(&allow, "src/../secrets/x"), Verdict::Ask);
        assert_eq!(verdict(&allow, "../src/a.rs"), Verdict::Ask);
    }
}
