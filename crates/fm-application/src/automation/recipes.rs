//! Keeps recipes in `recipes.json` and refuses anything a recipe must not contain.

use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use fm_transport_dto::{
    PdfActionDto, RecipeBaseDto, RecipeDocumentDto, RecipeDto, RecipeStepDto, RecipeTargetDto,
};

use crate::automation::plan::{unknown_tokens, valid_name, valid_sub_path};
use crate::error::ApplicationError;
use crate::media::pdf_edit::check_names;

const FILE_NAME: &str = "recipes.json";
pub(crate) const SCHEMA_VERSION: u32 = 1;
const MAX_RECIPES: usize = 200;
const MAX_STEPS: usize = 20;
const MAX_NAME_CHARS: usize = 80;

fn invalid(message: impl Into<String>) -> ApplicationError {
    ApplicationError::InvalidRequest(message.into())
}

fn validate_target(target: &RecipeTargetDto) -> Result<(), ApplicationError> {
    if let RecipeBaseDto::Prompt { name } = &target.base
        && name.trim().is_empty()
    {
        return Err(invalid("a prompted folder needs a name"));
    }
    if !valid_sub_path(&target.sub_path) || !unknown_tokens(&target.sub_path).is_empty() {
        return Err(invalid(format!("not a folder path: {}", target.sub_path)));
    }
    Ok(())
}

fn validate_template(template: &str) -> Result<(), ApplicationError> {
    if !valid_name(template) || !unknown_tokens(template).is_empty() {
        return Err(invalid(format!("not a file name: {template}")));
    }
    Ok(())
}

/// Checks a recipe and drops what must not be kept.
pub(crate) fn validate(mut recipe: RecipeDto) -> Result<RecipeDto, ApplicationError> {
    recipe.name = recipe.name.trim().to_owned();
    if recipe.name.is_empty() || recipe.name.chars().count() > MAX_NAME_CHARS {
        return Err(invalid("a recipe needs a name of at most 80 characters"));
    }
    if recipe.steps.is_empty() || recipe.steps.len() > MAX_STEPS {
        return Err(invalid("a recipe has between 1 and 20 steps"));
    }
    let last = recipe.steps.len() - 1;
    for (index, step) in recipe.steps.iter_mut().enumerate() {
        match step {
            RecipeStepDto::Rename { template } => validate_template(template)?,
            RecipeStepDto::Compress { name } => validate_template(name)?,
            RecipeStepDto::Move { target } | RecipeStepDto::Copy { target } => {
                validate_target(target)?;
            }
            RecipeStepDto::Trash => {
                if index != last {
                    return Err(invalid("nothing can follow moving to the trash"));
                }
            }
            RecipeStepDto::TransformImages { transform } => {
                if !valid_name(&format!("x{}", transform.suffix)) {
                    return Err(invalid("the suffix cannot be part of a file name"));
                }
            }
            RecipeStepDto::EditPdf { edit } => {
                // Credentials never reach a stored or shared recipe.
                edit.password = None;
                edit.remove_protection = false;
                // Page arrangements belong to one document, so they cannot be replayed.
                if edit.action == PdfActionDto::Arrange {
                    return Err(invalid("a page arrangement cannot be part of a recipe"));
                }
                // How many files a run gets is checked when it starts.
                check_names(edit, 1)?;
            }
        }
    }
    Ok(recipe)
}

/// The recipes on disk.
pub(crate) struct RecipeStore {
    path: PathBuf,
    directory: PathBuf,
    lock: Mutex<()>,
}

impl RecipeStore {
    pub(crate) fn new(directory: PathBuf) -> Self {
        Self {
            path: directory.join(FILE_NAME),
            directory,
            lock: Mutex::new(()),
        }
    }

    fn read(&self) -> Result<Vec<RecipeDto>, ApplicationError> {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(invalid(format!("recipes cannot be read: {error}"))),
        };
        parse(&bytes)
    }

    fn write(&self, recipes: Vec<RecipeDto>) -> Result<(), ApplicationError> {
        let failed =
            |error: &dyn std::fmt::Display| invalid(format!("recipes cannot be saved: {error}"));
        let bytes = serde_json::to_vec_pretty(&RecipeDocumentDto {
            schema_version: SCHEMA_VERSION,
            recipes,
        })
        .map_err(|error| failed(&error))?;
        fm_settings::atomic_write(&self.directory, FILE_NAME, &bytes)
            .map_err(|error| failed(&error))
    }

    pub(crate) fn list(&self) -> Result<Vec<RecipeDto>, ApplicationError> {
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        self.read()
    }

    /// Adds the recipe or replaces the one with its id.
    pub(crate) fn save(&self, recipe: RecipeDto) -> Result<RecipeDto, ApplicationError> {
        let recipe = validate(recipe)?;
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        let mut recipes = self.read()?;
        if let Some(existing) = recipes.iter_mut().find(|existing| existing.id == recipe.id) {
            *existing = recipe.clone();
        } else if recipes.len() < MAX_RECIPES {
            recipes.push(recipe.clone());
        } else {
            return Err(invalid("too many recipes"));
        }
        self.write(recipes)?;
        Ok(recipe)
    }

    pub(crate) fn delete(&self, id: uuid::Uuid) -> Result<(), ApplicationError> {
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        let mut recipes = self.read()?;
        recipes.retain(|recipe| recipe.id != id);
        self.write(recipes)
    }

    /// Adds the recipes of an exported document under new identifiers.
    pub(crate) fn import(&self, text: &str) -> Result<Vec<RecipeDto>, ApplicationError> {
        let mut imported = parse(text.as_bytes())?;
        if imported.is_empty() || imported.len() > MAX_RECIPES {
            return Err(invalid("there are no recipes to import"));
        }
        for recipe in &mut imported {
            *recipe = validate(recipe.clone())?;
        }
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        let mut recipes = self.read()?;
        // A recipe keeps its id, which rules name, unless another one already has it.
        let mut ids: std::collections::HashSet<_> =
            recipes.iter().map(|recipe| recipe.id).collect();
        for recipe in &mut imported {
            if !ids.insert(recipe.id) {
                recipe.id = uuid::Uuid::new_v4();
                ids.insert(recipe.id);
            }
        }
        if recipes.len() + imported.len() > MAX_RECIPES {
            return Err(invalid("too many recipes"));
        }
        recipes.extend(imported.iter().cloned());
        self.write(recipes)?;
        Ok(imported)
    }
}

/// Reads a recipe document. A newer schema is refused rather than partly understood.
fn parse(bytes: &[u8]) -> Result<Vec<RecipeDto>, ApplicationError> {
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| invalid("not a recipe document"))?;
    let version = value
        .get("schemaVersion")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| invalid("not a recipe document"))?;
    if version > u64::from(SCHEMA_VERSION) {
        return Err(invalid(
            "these recipes come from a newer version of Procyon",
        ));
    }
    serde_json::from_value::<RecipeDocumentDto>(value)
        .map(|document| document.recipes)
        .map_err(|error| invalid(format!("not a recipe document: {error}")))
}
