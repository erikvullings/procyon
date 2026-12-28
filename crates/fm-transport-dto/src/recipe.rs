//! Declarative automation recipes (task 0167). A recipe is data: an allowlisted list of typed
//! steps. It cannot hold code, shell commands or credentials.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{ImageTransformDto, LocationDto, PdfEditDto};

/// Where a step puts things.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum RecipeBaseDto {
    /// The folder each item is in.
    SameFolder,
    /// The active pane's folder.
    ActivePane,
    /// The other pane's folder.
    OppositePane,
    /// A fixed folder.
    Folder {
        /// The folder.
        location: LocationDto,
    },
    /// A folder asked for when the recipe runs.
    Prompt {
        /// The parameter's name.
        name: String,
    },
}

/// A destination folder, possibly below a base and built from tokens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RecipeTargetDto {
    /// The starting folder.
    pub base: RecipeBaseDto,
    /// Folders below it, such as `Invoices/{year}`; missing ones are created.
    #[serde(default)]
    pub sub_path: String,
}

/// One step. Each step works on what the previous one produced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum RecipeStepDto {
    /// Give each item a new name.
    Rename {
        /// Tokens: `{name}`, `{ext}`, `{date}`, `{year}`, `{month}`, `{day}`, `{counter}`.
        template: String,
    },
    /// Move into a folder.
    Move {
        /// Where to.
        target: RecipeTargetDto,
    },
    /// Copy into a folder; later steps work on the copies.
    Copy {
        /// Where to.
        target: RecipeTargetDto,
    },
    /// Move to the trash. Nothing is left for later steps.
    Trash,
    /// Pack all items into one ZIP beside the first.
    Compress {
        /// The archive's name, with the same tokens as `rename`.
        name: String,
    },
    /// Resize, convert, rotate or strip pictures into new files.
    TransformImages {
        /// What to do.
        transform: ImageTransformDto,
    },
    /// Merge, split, edit or compress PDFs into new files.
    EditPdf {
        /// What to do.
        edit: PdfEditDto,
    },
}

/// What happens when a name is taken. Recipes never overwrite.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum RecipeConflictDto {
    /// Ask in the operation centre.
    #[default]
    Ask,
    /// Leave the item out.
    Skip,
    /// Keep both under a new name.
    RenameNew,
}

/// What happens when a step does not succeed for every item.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum RecipeFailurePolicyDto {
    /// Do not start further steps.
    #[default]
    Stop,
    /// Carry on with the items that did succeed.
    Continue,
}

/// A named recipe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RecipeDto {
    /// Stable identifier.
    pub id: Uuid,
    /// Shown in lists and the command palette.
    pub name: String,
    /// Run in order.
    pub steps: Vec<RecipeStepDto>,
    /// Name conflicts.
    #[serde(default)]
    pub conflict_policy: RecipeConflictDto,
    /// Partial failure.
    #[serde(default)]
    pub on_failure: RecipeFailurePolicyDto,
}

/// The stored or exported form of one or more recipes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RecipeDocumentDto {
    /// Version of the step schema.
    pub schema_version: u32,
    /// The recipes.
    pub recipes: Vec<RecipeDto>,
}

/// What a run works on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RecipeContextDto {
    /// The selection, or the entry at the cursor.
    pub selection: Vec<LocationDto>,
    /// The active pane's folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<LocationDto>,
    /// The other pane's folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opposite: Option<LocationDto>,
    /// Folders chosen for `prompt` targets.
    #[serde(default)]
    pub folders: BTreeMap<String, LocationDto>,
}

/// Why a step cannot run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RecipeProblemDto {
    /// Stable code.
    pub code: String,
    /// The item or value concerned.
    #[serde(default)]
    pub subject: String,
}

/// What one step would do with one item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RecipePlannedItemDto {
    /// Name before the step.
    pub from: String,
    /// Resulting location; absent when only known once the step has run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<LocationDto>,
}

/// What one step would do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RecipePlannedStepDto {
    /// The items it works on.
    pub items: Vec<RecipePlannedItemDto>,
    /// Needs a yes before the run.
    pub requires_confirmation: bool,
    /// Reasons it cannot run.
    pub problems: Vec<RecipeProblemDto>,
}

/// The preflight of a recipe: nothing has been changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RecipePreviewDto {
    /// One entry per step.
    pub steps: Vec<RecipePlannedStepDto>,
    /// No step has a problem.
    pub runnable: bool,
}

/// Starts a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RunRecipeRequestDto {
    /// Which recipe.
    pub recipe_id: Uuid,
    /// What it works on.
    pub context: RecipeContextDto,
    /// The person agreed to the steps that need it.
    #[serde(default)]
    pub confirmed: bool,
}

/// Where a run is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum RecipeRunStateDto {
    /// In progress.
    Running,
    /// Every step ran.
    Completed,
    /// Stopped by the failure policy.
    Failed,
    /// Cancelled by the person.
    Cancelled,
}

/// A run of a recipe. Its steps are ordinary operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RecipeRunDto {
    /// Identifies the run.
    pub id: Uuid,
    /// The recipe's name.
    pub name: String,
    /// State.
    pub state: RecipeRunStateDto,
    /// Zero-based step in progress, or the last one reached.
    pub step: u32,
    /// Number of steps.
    pub steps: u32,
    /// The operations started, in order.
    pub operations: Vec<Uuid>,
    /// Why it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<RecipeProblemDto>,
}

/// An exported recipe document to add.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImportRecipesRequestDto {
    /// The document's text.
    pub document: String,
}
