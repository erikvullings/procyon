//! Automation rules (task 0533).

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use fm_transport_dto::{AutomationRuleDto, LocationDto, RuleActivityDto, RuleDryRunDto};
use uuid::Uuid;

use super::FileManagerService;
use crate::error::ApplicationError;

const TICK: Duration = Duration::from_secs(1);

impl FileManagerService {
    /// Starts watching for the enabled rules' triggers. Hosts call this once; rules run only while
    /// the host does.
    pub fn start_automation(&self) {
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let engine = Arc::downgrade(&self.rules);
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(TICK);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                ticker.tick().await;
                let Some(engine) = engine.upgrade() else {
                    break;
                };
                engine.tick(Utc::now()).await;
            }
        });
    }

    /// Installs the host's filesystem access policy for rules.
    pub fn set_automation_access(
        &self,
        access: impl Fn(&LocationDto) -> bool + Send + Sync + 'static,
    ) {
        self.rules.set_access(Arc::new(access));
    }

    /// One look at every enabled rule, at a time the caller gives.
    #[doc(hidden)]
    pub async fn automation_tick(&self, now: DateTime<Utc>) {
        self.rules.tick(now).await;
    }

    /// The stored rules.
    ///
    /// # Errors
    /// The rules file cannot be read.
    pub fn list_rules(&self) -> Result<Vec<AutomationRuleDto>, ApplicationError> {
        self.rules.store.list()
    }

    /// Adds or replaces a rule.
    ///
    /// # Errors
    /// The rule is not valid or its recipe cannot run unattended.
    pub fn save_rule(
        &self,
        rule: AutomationRuleDto,
    ) -> Result<AutomationRuleDto, ApplicationError> {
        self.rules.save(rule)
    }

    /// Removes a rule.
    ///
    /// # Errors
    /// The rules file cannot be written.
    pub fn delete_rule(&self, id: Uuid) -> Result<(), ApplicationError> {
        self.rules.store.delete(id)
    }

    /// Adds the rules of an exported document, disabled.
    ///
    /// # Errors
    /// The document is not valid or names recipes that do not exist.
    pub fn import_rules(&self, document: &str) -> Result<Vec<AutomationRuleDto>, ApplicationError> {
        self.rules.import(document)
    }

    /// What a rule would do with what is there now; nothing is changed.
    ///
    /// # Errors
    /// The rule is not valid, or its folder cannot be listed.
    pub async fn dry_run_rule(
        &self,
        rule: AutomationRuleDto,
    ) -> Result<RuleDryRunDto, ApplicationError> {
        self.rules.dry_run(rule).await
    }

    /// What rules have done, newest first.
    #[must_use]
    pub fn rule_activity(&self) -> Vec<RuleActivityDto> {
        self.rules.store.activity()
    }
}
