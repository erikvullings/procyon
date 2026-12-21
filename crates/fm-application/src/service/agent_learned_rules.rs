//! The `FileManagerService` side of rules proposed from repeated approvals (task 0409): where an
//! accepted rule is written. The counting and the proposals live in
//! [`crate::agent::learned_rules`]; an accepted rule is an ordinary, learned-marked `allow` rule in
//! the person's permission settings.

use fm_settings::{AgentPermission, AgentPermissionRule};
use sendril_agent::{Permission, PermissionRule};

use super::*;
use crate::agent::learned_rules::{LearningTooling, RuleSink};

impl FileManagerService {
    /// What a request needs to count approvals and offer rules, with the threshold from the
    /// settings.
    pub(super) fn learning_tooling(&self) -> LearningTooling<'_> {
        LearningTooling {
            store: &self.agent_learned_rules,
            sink: self,
            threshold: self.agent_permissions().rule_suggestion_threshold,
        }
    }
}

impl RuleSink for FileManagerService {
    fn accept(&self, rule: &PermissionRule) -> bool {
        if rule.permission != Permission::Allow {
            return false;
        }
        let mut settings = self
            .settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let present = |settings: &Settings| {
            settings.agent_permissions.rules.iter().any(|existing| {
                existing.permission == AgentPermission::Allow
                    && existing.tool == rule.tool
                    && existing.pattern == rule.pattern
            })
        };
        if present(&settings) {
            return true;
        }
        let mut updated = settings.clone();
        updated.agent_permissions.rules.push(AgentPermissionRule {
            tool: rule.tool.clone(),
            pattern: rule.pattern.clone(),
            permission: AgentPermission::Allow,
            learned: true,
        });
        updated.agent_permissions.sanitize();
        if !present(&updated) || self.settings_store.save(&updated).is_err() {
            return false;
        }
        *settings = updated;
        true
    }
}
