//! What the assistants may do without asking (task 0391): the default permission mode of a new
//! conversation and the person's allow/ask/deny rules. The agent harness decides with them before
//! every tool call.

use serde::{Deserialize, Serialize};

/// Most rules kept.
pub const MAX_AGENT_PERMISSION_RULES: usize = 200;
/// Longest tool or subject pattern, in characters.
pub const MAX_AGENT_PERMISSION_PATTERN_CHARS: usize = 512;

/// How much the assistants may do without asking, before rules.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentPermissionMode {
    /// Read-only: looking things up runs; changes and commands are refused.
    Plan,
    /// Looking things up runs; everything else asks.
    #[default]
    Ask,
    /// Also changes files in the working folder without asking.
    AcceptEdits,
    /// Runs everything without asking, except tools from outside the app.
    Auto,
}

/// What a rule decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentPermission {
    /// Runs without asking.
    Allow,
    /// Asks the person.
    Ask,
    /// Does not run.
    Deny,
}

/// One rule: a tool name glob, an optional subject glob (paths, command line, URL), a decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentPermissionRule {
    /// The tool names it covers (`edit_file`, `github__*`, `*`).
    pub tool: String,
    /// The subjects it covers (`*.env`, `git status*`); none covers every call of the tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    /// What it decides.
    pub permission: AgentPermission,
    /// Whether the person accepted it from an approval prompt rather than writing it (task
    /// 0409); the permissions list marks such rules so they are easy to review and remove.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub learned: bool,
}

/// How many approvals of the same kind of call, with no denial between, make the approval prompt
/// offer a rule (task 0409).
pub const DEFAULT_RULE_SUGGESTION_THRESHOLD: u32 = 3;

/// The default mode and the rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentPermissionSettings {
    /// The mode a new conversation or terminal session starts in.
    pub default_mode: AgentPermissionMode,
    /// The rules, in the order the person wrote them.
    pub rules: Vec<AgentPermissionRule>,
    /// Whether the assistants may run commands themselves (`exec`, task 0392). Off by default:
    /// commands run as the person, without an operating-system sandbox.
    pub allow_commands: bool,
    /// Whether a harmless command that runs inside the operating-system sandbox needs no approval
    /// (task 0476). Off by default: the sandbox profile is a security boundary a person signs off.
    pub sandboxed_auto: bool,
    /// Whether the model may write a script that calls the read-only tools (`run_code`, task
    /// 0469). Off by default.
    pub run_code: bool,
    /// The address of a SearXNG instance for `web_search` (task 0472); empty hides the tool.
    pub web_search_url: String,
    /// Approvals of the same kind of call after which a rule is offered; 0 never offers one
    /// (task 0409).
    pub rule_suggestion_threshold: u32,
}

impl Default for AgentPermissionSettings {
    fn default() -> Self {
        Self {
            default_mode: AgentPermissionMode::default(),
            rules: Vec::new(),
            allow_commands: false,
            sandboxed_auto: false,
            run_code: false,
            web_search_url: String::new(),
            rule_suggestion_threshold: DEFAULT_RULE_SUGGESTION_THRESHOLD,
        }
    }
}

impl AgentPermissionSettings {
    /// Trims patterns, drops rules without a tool, duplicates and overlong patterns, and keeps at
    /// most [`MAX_AGENT_PERMISSION_RULES`].
    pub fn sanitize(&mut self) {
        self.web_search_url = self.web_search_url.trim().to_owned();
        if self.web_search_url.chars().count() > MAX_AGENT_PERMISSION_PATTERN_CHARS {
            self.web_search_url.clear();
        }
        let mut kept: Vec<AgentPermissionRule> = Vec::with_capacity(self.rules.len());
        for mut rule in std::mem::take(&mut self.rules) {
            rule.tool = rule.tool.trim().to_owned();
            rule.pattern = rule
                .pattern
                .map(|pattern| pattern.trim().to_owned())
                .filter(|pattern| !pattern.is_empty());
            let too_long = |text: &str| text.chars().count() > MAX_AGENT_PERMISSION_PATTERN_CHARS;
            if rule.tool.is_empty()
                || too_long(&rule.tool)
                || rule.pattern.as_deref().is_some_and(too_long)
                || kept.contains(&rule)
            {
                continue;
            }
            kept.push(rule);
            if kept.len() == MAX_AGENT_PERMISSION_RULES {
                break;
            }
        }
        self.rules = kept;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(tool: &str, pattern: Option<&str>) -> AgentPermissionRule {
        AgentPermissionRule {
            tool: tool.to_owned(),
            pattern: pattern.map(str::to_owned),
            permission: AgentPermission::Deny,
            learned: false,
        }
    }

    #[test]
    fn sanitize_trims_and_drops_empty_duplicate_and_overlong_rules() {
        let mut settings = AgentPermissionSettings {
            default_mode: AgentPermissionMode::Plan,
            rules: vec![
                rule(" edit_file ", Some(" *.env ")),
                rule("edit_file", Some("*.env")),
                rule("  ", None),
                rule("web_fetch", Some("   ")),
                rule(&"x".repeat(MAX_AGENT_PERMISSION_PATTERN_CHARS + 1), None),
            ],
            allow_commands: false,
            ..AgentPermissionSettings::default()
        };
        settings.sanitize();
        assert_eq!(
            settings.rules,
            [rule("edit_file", Some("*.env")), rule("web_fetch", None)]
        );
        assert_eq!(settings.default_mode, AgentPermissionMode::Plan);
    }

    #[test]
    fn sanitize_keeps_at_most_the_rule_limit() {
        let mut settings = AgentPermissionSettings {
            default_mode: AgentPermissionMode::Ask,
            rules: (0..MAX_AGENT_PERMISSION_RULES + 5)
                .map(|index| rule(&format!("tool{index}"), None))
                .collect(),
            allow_commands: false,
            ..AgentPermissionSettings::default()
        };
        settings.sanitize();
        assert_eq!(settings.rules.len(), MAX_AGENT_PERMISSION_RULES);
    }

    #[test]
    fn sanitizing_trims_the_search_address_and_drops_an_absurd_one() {
        let mut settings = AgentPermissionSettings {
            web_search_url: "  http://localhost:8080 ".to_owned(),
            ..AgentPermissionSettings::default()
        };
        settings.sanitize();
        assert_eq!(settings.web_search_url, "http://localhost:8080");
        settings.web_search_url = "h".repeat(MAX_AGENT_PERMISSION_PATTERN_CHARS + 1);
        settings.sanitize();
        assert!(settings.web_search_url.is_empty());
    }

    #[test]
    fn missing_settings_read_as_ask_without_rules_or_commands() {
        let settings: AgentPermissionSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(settings, AgentPermissionSettings::default());
        let json = serde_json::to_value(AgentPermissionSettings {
            default_mode: AgentPermissionMode::AcceptEdits,
            rules: vec![rule("run_command", Some("rm *"))],
            allow_commands: true,
            ..AgentPermissionSettings::default()
        })
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "defaultMode": "acceptEdits",
                "rules": [{"tool": "run_command", "pattern": "rm *", "permission": "deny"}],
                "allowCommands": true,
                "sandboxedAuto": false,
                "runCode": false,
                "webSearchUrl": "",
                "ruleSuggestionThreshold": 3
            })
        );
    }
}
