//! Keeps rules in `rules.json`, when they last fired in `rule_state.json` and what they did in
//! `rule_activity.json`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use chrono::{DateTime, Utc};
use fm_transport_dto::{
    AutomationRuleDocumentDto, AutomationRuleDto, RecipeBaseDto, RecipeDto, RecipeStepDto,
    RuleActivityDto, RuleScheduleDto, RuleTriggerDto,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use uuid::Uuid;

use crate::automation::conditions;
use crate::automation::triggers::parse_time;
use crate::error::ApplicationError;

const RULES_FILE: &str = "rules.json";
const STATE_FILE: &str = "rule_state.json";
const ACTIVITY_FILE: &str = "rule_activity.json";
const SCHEMA_VERSION: u32 = 1;
const MAX_RULES: usize = 100;
const MAX_ACTIVITY: usize = 500;
const MAX_NAME_CHARS: usize = 80;
const MAX_HOURS: u32 = 24 * 365;

fn invalid(message: impl Into<String>) -> ApplicationError {
    ApplicationError::InvalidRequest(message.into())
}

/// Checks a rule against the recipe it runs.
pub(crate) fn validate(
    mut rule: AutomationRuleDto,
    recipes: &[RecipeDto],
) -> Result<AutomationRuleDto, ApplicationError> {
    rule.name = rule.name.trim().to_owned();
    if rule.name.is_empty() || rule.name.chars().count() > MAX_NAME_CHARS {
        return Err(invalid("a rule needs a name of at most 80 characters"));
    }
    conditions::validate(&rule.conditions)?;
    match &rule.trigger {
        RuleTriggerDto::Schedule { schedule, .. } => {
            let valid = match schedule {
                RuleScheduleDto::Daily { time } => parse_time(time).is_some(),
                RuleScheduleDto::Weekly { weekday, time } => {
                    *weekday < 7 && parse_time(time).is_some()
                }
                RuleScheduleDto::EveryHours { hours } => (1..=MAX_HOURS).contains(hours),
            };
            if !valid {
                return Err(invalid("not a valid schedule"));
            }
        }
        RuleTriggerDto::VolumeMounted { volume } if volume.trim().is_empty() => {
            return Err(invalid("name the volume"));
        }
        _ => {}
    }
    let recipe = recipes
        .iter()
        .find(|recipe| recipe.id == rule.recipe_id)
        .ok_or_else(|| invalid("the rule's recipe does not exist"))?;
    check_unattended(recipe)?;
    if rule.enabled && !rule.allow_trash && trashes(recipe) {
        return Err(invalid("agree that this rule may move files to the trash"));
    }
    rule.paused_reason = None;
    Ok(rule)
}

pub(crate) fn trashes(recipe: &RecipeDto) -> bool {
    recipe
        .steps
        .iter()
        .any(|step| matches!(step, RecipeStepDto::Trash))
}

/// Nobody is there to pick a folder or an other pane when a rule runs.
fn check_unattended(recipe: &RecipeDto) -> Result<(), ApplicationError> {
    let asks = recipe.steps.iter().any(|step| {
        matches!(
            step,
            RecipeStepDto::Move { target } | RecipeStepDto::Copy { target }
                if matches!(
                    target.base,
                    RecipeBaseDto::OppositePane | RecipeBaseDto::Prompt { .. }
                )
        )
    });
    if asks {
        return Err(invalid(
            "a rule cannot run a recipe that asks for a folder or uses the other pane",
        ));
    }
    Ok(())
}

pub(crate) struct RuleStore {
    directory: PathBuf,
    writing: Mutex<()>,
}

impl RuleStore {
    pub(crate) fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            writing: Mutex::new(()),
        }
    }

    pub(crate) fn list(&self) -> Result<Vec<AutomationRuleDto>, ApplicationError> {
        let Some(document) = read::<AutomationRuleDocumentDto>(&self.directory.join(RULES_FILE))?
        else {
            return Ok(Vec::new());
        };
        if document.schema_version > SCHEMA_VERSION {
            return Err(invalid("the rules were written by a newer version"));
        }
        Ok(document.rules)
    }

    /// Changes the stored rules as one step.
    fn change<T>(
        &self,
        change: impl FnOnce(&mut Vec<AutomationRuleDto>) -> Result<T, ApplicationError>,
    ) -> Result<T, ApplicationError> {
        let _guard = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let mut rules = self.list()?;
        let result = change(&mut rules)?;
        if rules.len() > MAX_RULES {
            return Err(invalid("too many rules"));
        }
        write(
            &self.directory.join(RULES_FILE),
            &AutomationRuleDocumentDto {
                schema_version: SCHEMA_VERSION,
                rules,
            },
        )?;
        Ok(result)
    }

    pub(crate) fn save(
        &self,
        rule: AutomationRuleDto,
        recipes: &[RecipeDto],
    ) -> Result<AutomationRuleDto, ApplicationError> {
        let rule = validate(rule, recipes)?;
        self.change(|rules| {
            match rules.iter_mut().find(|existing| existing.id == rule.id) {
                Some(existing) => *existing = rule.clone(),
                None => rules.push(rule.clone()),
            }
            Ok(rule)
        })
    }

    pub(crate) fn delete(&self, id: Uuid) -> Result<(), ApplicationError> {
        self.change(|rules| {
            rules.retain(|rule| rule.id != id);
            Ok(())
        })
    }

    /// Stops a rule until the person saves it again.
    pub(crate) fn pause(&self, id: Uuid, reason: &str) -> Result<(), ApplicationError> {
        self.change(|rules| {
            if let Some(rule) = rules.iter_mut().find(|rule| rule.id == id) {
                rule.paused_reason = Some(reason.to_owned());
            }
            Ok(())
        })
    }

    /// Adds the rules of an exported document, disabled and under new identities.
    pub(crate) fn import(
        &self,
        document: &str,
        recipes: &[RecipeDto],
    ) -> Result<Vec<AutomationRuleDto>, ApplicationError> {
        let document: AutomationRuleDocumentDto =
            serde_json::from_str(document).map_err(|_| invalid("not a rules document"))?;
        if document.schema_version > SCHEMA_VERSION {
            return Err(invalid("the rules were written by a newer version"));
        }
        let imported = document
            .rules
            .into_iter()
            .map(|rule| {
                validate(
                    AutomationRuleDto {
                        id: Uuid::new_v4(),
                        enabled: false,
                        allow_trash: false,
                        ..rule
                    },
                    recipes,
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.change(|rules| {
            rules.extend(imported.clone());
            Ok(imported)
        })
    }

    pub(crate) fn last_fired(&self, id: Uuid) -> Option<DateTime<Utc>> {
        self.fired_times().get(&id).copied()
    }

    pub(crate) fn set_last_fired(&self, id: Uuid, at: DateTime<Utc>) {
        let _guard = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let mut times = self.fired_times();
        times.insert(id, at);
        if let Err(error) = write(&self.directory.join(STATE_FILE), &times) {
            tracing::warn!(%error, "could not save when a rule fired");
        }
    }

    fn fired_times(&self) -> BTreeMap<Uuid, DateTime<Utc>> {
        read(&self.directory.join(STATE_FILE))
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    /// Newest first.
    pub(crate) fn activity(&self) -> Vec<RuleActivityDto> {
        read(&self.directory.join(ACTIVITY_FILE))
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    pub(crate) fn record(&self, entry: RuleActivityDto) {
        let _guard = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let mut entries = self.activity();
        entries.insert(0, entry);
        entries.truncate(MAX_ACTIVITY);
        if let Err(error) = write(&self.directory.join(ACTIVITY_FILE), &entries) {
            tracing::warn!(%error, "could not save the rule activity");
        }
    }
}

fn read<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, ApplicationError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            tracing::warn!(%error, "could not read the automation rules");
            return Err(ApplicationError::Internal);
        }
    };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|_| invalid("the automation rules file is damaged"))
}

fn write<T: Serialize>(path: &Path, value: &T) -> Result<(), ApplicationError> {
    let failed = |error: std::io::Error| {
        tracing::warn!(%error, "could not save the automation rules");
        ApplicationError::Internal
    };
    let text = serde_json::to_string_pretty(value).map_err(|_| ApplicationError::Internal)?;
    if let Some(directory) = path.parent() {
        std::fs::create_dir_all(directory).map_err(failed)?;
    }
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, text).map_err(failed)?;
    std::fs::rename(&temporary, path).map_err(failed)
}
