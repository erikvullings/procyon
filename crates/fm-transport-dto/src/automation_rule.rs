//! Automation rules (task 0533): run a recipe when something happens.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{LocationDto, OperationKindDto, RecipeConflictDto, RecipePreviewDto};

/// When a scheduled rule fires, in local time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
/// Missing docs.
#[allow(
    missing_docs,
    reason = "the variant documentation describes the fields"
)]
pub enum RuleScheduleDto {
    /// Every day at `HH:MM`.
    Daily { time: String },
    /// Once a week; `weekday` 0 is Monday.
    Weekly { weekday: u8, time: String },
    /// Every so many hours.
    EveryHours { hours: u32 },
}

/// What sets a rule off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
/// Missing docs.
#[allow(
    missing_docs,
    reason = "the variant documentation describes the fields"
)]
pub enum RuleTriggerDto {
    /// A file appears or changes in a folder and then stops growing.
    Folder {
        folder: LocationDto,
        #[serde(default)]
        include_subfolders: bool,
    },
    /// At set times, on what is then in the folder.
    Schedule {
        folder: LocationDto,
        schedule: RuleScheduleDto,
    },
    /// A volume with this name or mount path appears.
    VolumeMounted { volume: String },
    /// An operation of this kind completes, on what it produced.
    OperationCompleted { kind: OperationKindDto },
}

/// How several conditions combine.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum RuleMatchDto {
    /// Every one.
    #[default]
    All,
    /// At least one.
    Any,
}

/// Which of a file's two dates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum RuleDateFieldDto {
    /// When it last changed.
    Modified,
    /// When it was made.
    Created,
}

/// One test of a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
/// Missing docs.
#[allow(
    missing_docs,
    reason = "the variant documentation describes the fields"
)]
pub enum RuleConditionDto {
    /// `*invoice*.pdf`, ignoring case.
    NameGlob { pattern: String },
    /// A regular expression found anywhere in the name.
    NameRegex { pattern: String },
    /// One of these extensions, without dots.
    Extension { extensions: Vec<String> },
    /// Size in bytes; folders never match.
    Size {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max: Option<u64>,
    },
    /// Age in days of one of the file's dates.
    Age {
        field: RuleDateFieldDto,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        older_than_days: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        newer_than_days: Option<u32>,
    },
    /// A folder or a file.
    Kind { folder: bool },
    /// Carries this Procyon tag.
    Tag { tag: String },
    /// The EXIF camera contains this text.
    Camera { contains: String },
    /// Lies in or below this folder.
    Location { under: LocationDto },
}

/// Conditions combined one way.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RuleGroupDto {
    /// All or any.
    #[serde(rename = "match", default)]
    pub mode: RuleMatchDto,
    /// The tests.
    pub conditions: Vec<RuleConditionDto>,
}

/// Groups combined one way; no groups match every file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RuleConditionsDto {
    /// All or any.
    #[serde(rename = "match", default)]
    pub mode: RuleMatchDto,
    /// The groups of tests.
    #[serde(default)]
    pub groups: Vec<RuleGroupDto>,
}

/// A trigger, conditions and the recipe to run on the files that match.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AutomationRuleDto {
    /// Identifies it.
    pub id: Uuid,
    /// Its name.
    pub name: String,
    /// Rules start disabled.
    #[serde(default)]
    pub enabled: bool,
    /// What sets it off.
    pub trigger: RuleTriggerDto,
    /// The tests.
    #[serde(default)]
    pub conditions: RuleConditionsDto,
    /// The recipe it runs.
    pub recipe_id: Uuid,
    /// When a name is taken.
    #[serde(default)]
    pub conflict_policy: RecipeConflictDto,
    /// Run a missed schedule or volume once at the next start.
    #[serde(default)]
    pub catch_up: bool,
    /// The person agreed that this rule may move files to the trash unattended.
    #[serde(default)]
    pub allow_trash: bool,
    /// Why the rule stopped itself; cleared by saving it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused_reason: Option<String>,
}

/// The stored and exported form of a set of rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AutomationRuleDocumentDto {
    /// The document format.
    pub schema_version: u32,
    /// The rules.
    pub rules: Vec<AutomationRuleDto>,
}

/// An exported rules document to add.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImportRulesRequestDto {
    /// The document's text.
    pub document: String,
}

/// What a rule would do with what is there now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RuleDryRunDto {
    /// The files the conditions match.
    pub files: Vec<LocationDto>,
    /// The recipe's steps on them; absent when nothing matches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<RecipePreviewDto>,
}

/// One time a rule ran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RuleActivityDto {
    /// The rule.
    pub rule_id: Uuid,
    /// Its name then.
    pub rule_name: String,
    /// When.
    pub at: DateTime<Utc>,
    /// What it ran on.
    pub files: Vec<LocationDto>,
    /// The operations it started, for undo in the operation centre.
    pub operations: Vec<Uuid>,
    /// `completed`, `failed`, `cancelled` or `notStarted`.
    pub outcome: String,
    /// Why it did not complete.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}
