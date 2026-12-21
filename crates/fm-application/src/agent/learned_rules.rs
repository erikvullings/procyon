//! Rules the assistants propose from repeated approvals (task 0409).
//!
//! Each approval of a call is counted under the rule that would have covered it
//! ([`sendril_agent::generalize_call`]). A denial of a call the rule covers resets the count. Once the
//! count reaches the threshold, the next approval prompt for a covered call carries the rule as a
//! proposal; the person accepts it (it becomes an ordinary `allow` rule in their settings, marked
//! learned), or asks not to be offered it again.
//!
//! Nothing here adds or widens a rule by itself, and a proposal is dropped when it could cover
//! what a `deny` or `ask` rule restricts. The file holds rule keys and counts only (no paths of
//! files, no output), small and versioned, read-merge-written under a lock like the friction
//! statistics.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::OpenOptions;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use fs2::FileExt;
use sendril_agent::command_effects::CommandSite;
use sendril_agent::{
    Permission, PermissionRule, RuleProposal, conflicts_with_rules, generalize_call, rule_key,
};
use serde::{Deserialize, Serialize};

/// The file's name inside the folder it is kept in.
pub(crate) const FILE_NAME: &str = "agent-learned-rules.json";

/// The format of the file; a newer one is left alone.
const VERSION: u32 = 1;

/// Most candidate rules counted; a new one past the cap is not counted.
const MAX_COUNTED: usize = 512;
/// Most suppressions kept.
const MAX_SUPPRESSED: usize = 512;

/// Where an accepted rule is written: the person's permission settings.
pub(crate) trait RuleSink: Send + Sync {
    /// Adds `rule` as a learned `allow` rule; whether it is in the settings afterwards.
    fn accept(&self, rule: &PermissionRule) -> bool;
}

/// What a request needs to learn from approvals.
#[derive(Clone, Copy)]
pub(crate) struct LearningTooling<'a> {
    pub(crate) store: &'a LearnedRules,
    pub(crate) sink: &'a dyn RuleSink,
    /// Approvals after which a rule is offered; 0 never offers one.
    pub(crate) threshold: u32,
}

/// A call as the rules see it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Call<'a> {
    pub(crate) tool: &'a str,
    pub(crate) subjects: &'a [String],
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Document {
    version: u32,
    counts: BTreeMap<String, u32>,
    suppressed: BTreeSet<String>,
}

/// The counts and suppressions, in one JSON file.
pub(crate) struct LearnedRules {
    path: PathBuf,
    lock_path: PathBuf,
    in_process: Mutex<()>,
}

impl LearnedRules {
    /// Counts in `directory` (created when first written).
    pub(crate) fn in_directory(directory: &std::path::Path) -> Self {
        Self {
            path: directory.join(FILE_NAME),
            lock_path: directory.join("agent-learned-rules.lock"),
            in_process: Mutex::new(()),
        }
    }

    /// Counts one approval under `key`; the new count.
    pub(crate) fn approved(&self, key: &str) -> u32 {
        let mut count = 0;
        self.update(|document| {
            if document.counts.contains_key(key) || document.counts.len() < MAX_COUNTED {
                let entry = document.counts.entry(key.to_owned()).or_default();
                *entry = entry.saturating_add(1);
                count = *entry;
            }
        });
        count
    }

    /// Resets every count whose rule covers `call`: the person said no to something it covers.
    pub(crate) fn declined(&self, call: Call<'_>) {
        self.update(|document| {
            document.counts.retain(|key, _| {
                !rule_of_key(key).is_some_and(|rule| rule.matches(call.tool, call.subjects))
            });
        });
    }

    /// Forgets the count of `key`: its rule was accepted.
    pub(crate) fn forget(&self, key: &str) {
        self.update(|document| {
            document.counts.remove(key);
        });
    }

    /// Never offers `key` again.
    pub(crate) fn suppress(&self, key: &str) {
        self.update(|document| {
            document.counts.remove(key);
            if document.suppressed.len() < MAX_SUPPRESSED {
                document.suppressed.insert(key.to_owned());
            }
        });
    }

    /// The approvals counted under `key`.
    pub(crate) fn count(&self, key: &str) -> u32 {
        self.read().counts.get(key).copied().unwrap_or(0)
    }

    /// Whether the person asked not to be offered `key`.
    pub(crate) fn is_suppressed(&self, key: &str) -> bool {
        self.read().suppressed.contains(key)
    }

    fn read(&self) -> Document {
        let _guard = self
            .in_process
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.load()
    }

    fn load(&self) -> Document {
        std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|text| serde_json::from_str::<Document>(&text).ok())
            .filter(|document| document.version <= VERSION)
            .unwrap_or_default()
    }

    /// Reads, changes and writes the file under both locks. A failure is logged and the change
    /// dropped: learning is a convenience and never fails a request.
    fn update(&self, change: impl FnOnce(&mut Document)) {
        let _guard = self
            .in_process
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let Some(parent) = self.path.parent() else {
            return;
        };
        if let Err(error) = std::fs::create_dir_all(parent) {
            tracing::warn!(%error, "could not create the learned-rules folder");
            return;
        }
        let lock = match OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&self.lock_path)
        {
            Ok(lock) => lock,
            Err(error) => {
                tracing::warn!(%error, "could not open the learned-rules lock");
                return;
            }
        };
        if let Err(error) = lock.lock_exclusive() {
            tracing::warn!(%error, "could not lock the learned rules");
            return;
        }
        let mut document = self.load();
        change(&mut document);
        document.version = VERSION;
        let temporary = self.path.with_extension("json.tmp");
        let written = serde_json::to_vec(&document)
            .map_err(std::io::Error::other)
            .and_then(|bytes| std::fs::write(&temporary, bytes))
            .and_then(|()| std::fs::rename(&temporary, &self.path));
        if let Err(error) = written {
            tracing::warn!(%error, "could not save the learned rules");
        }
        let _ = FileExt::unlock(&lock);
    }
}

/// The rule a stored key names (see [`sendril_agent::rule_key`]).
fn rule_of_key(key: &str) -> Option<PermissionRule> {
    let (tool, pattern) = key.split_once('\u{1f}')?;
    Some(PermissionRule {
        tool: tool.to_owned(),
        pattern: (!pattern.is_empty()).then(|| pattern.to_owned()),
        permission: Permission::Allow,
    })
}

/// One request's learning: the store, where accepted rules go, the rules already in force, the site
/// its commands run in, and the rules accepted during the request, which cover its later calls at once.
pub(crate) struct Learning<'a> {
    tooling: LearningTooling<'a>,
    rules: Vec<PermissionRule>,
    /// Where the request's commands run: what a command line is judged against (task 0429).
    site: CommandSite,
    accepted: Mutex<Vec<PermissionRule>>,
}

impl<'a> Learning<'a> {
    pub(crate) fn new(
        tooling: LearningTooling<'a>,
        rules: Vec<PermissionRule>,
        site: CommandSite,
    ) -> Self {
        Self {
            tooling,
            rules,
            site,
            accepted: Mutex::new(Vec::new()),
        }
    }

    /// Whether a rule accepted during this request already allows `call`.
    pub(crate) fn accepted_covers(&self, call: Call<'_>) -> bool {
        self.accepted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .any(|rule| rule.matches(call.tool, call.subjects))
    }

    /// The candidate for `call`, unless there is none, it could cover what a `deny` or `ask` rule
    /// restricts, the person already allows it, or asked not to see it.
    fn candidate(&self, call: Call<'_>) -> Option<PermissionRule> {
        if self.tooling.threshold == 0 {
            return None;
        }
        let candidate = generalize_call(call.tool, call.subjects, &self.site)?;
        let key = rule_key(&candidate);
        let settled = conflicts_with_rules(&candidate, &self.rules)
            || self.rules.iter().any(|rule| {
                rule.permission == Permission::Allow
                    && rule.tool == candidate.tool
                    && rule.pattern == candidate.pattern
            })
            || self.tooling.store.is_suppressed(&key);
        (!settled).then_some(candidate)
    }

    /// The proposal that goes with the approval of `call`, once enough approvals were counted.
    pub(crate) fn proposal(&self, call: Call<'_>) -> Option<RuleProposal> {
        let candidate = self.candidate(call)?;
        if self.tooling.store.count(&rule_key(&candidate)) < self.tooling.threshold {
            return None;
        }
        Some(RuleProposal { rule: candidate })
    }

    /// The person asked not to be offered `offered` again. It does not decide the call.
    pub(crate) fn suppress(&self, offered: &RuleProposal) {
        self.tooling.store.suppress(&rule_key(&offered.rule));
    }

    /// The person approved `call`: counts it, or accepts the offered rule. A rule is accepted only
    /// when it is the one this backend would offer for `call` right now (never one the answer
    /// merely names), so a command the generalisation refuses can never become a rule.
    pub(crate) fn approved(&self, call: Call<'_>, offered: Option<&RuleProposal>, accept: Accept) {
        match (accept, offered) {
            (Accept::Always, Some(offered))
                if self.candidate(call).as_ref() == Some(&offered.rule) =>
            {
                if self.tooling.sink.accept(&offered.rule) {
                    self.tooling.store.forget(&rule_key(&offered.rule));
                    self.accepted
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(offered.rule.clone());
                }
            }
            _ => {
                if let Some(candidate) = self.candidate(call) {
                    self.tooling.store.approved(&rule_key(&candidate));
                }
            }
        }
    }

    /// The person declined `call`: the counts of the rules covering it start over.
    pub(crate) fn declined(&self, call: Call<'_>) {
        if self.tooling.threshold > 0 {
            self.tooling.store.declined(call);
        }
    }
}

/// How the person approved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Accept {
    /// A plain yes.
    Once,
    /// A yes, and add the offered rule.
    Always,
}

#[cfg(test)]
mod tests;
