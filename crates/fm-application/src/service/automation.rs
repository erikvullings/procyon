//! Recipes (task 0167); the work is in [`crate::automation`].

use fm_transport_dto::{RecipeDto, RecipePreviewDto, RecipeRunDto, RunRecipeRequestDto};
use uuid::Uuid;

use crate::error::ApplicationError;
use crate::service::FileManagerService;

impl FileManagerService {
    /// The stored recipes.
    pub fn list_recipes(&self) -> Result<Vec<RecipeDto>, ApplicationError> {
        self.automation.store.list()
    }

    /// Adds or replaces a recipe.
    pub fn save_recipe(&self, recipe: RecipeDto) -> Result<RecipeDto, ApplicationError> {
        self.automation.store.save(recipe)
    }

    /// Removes a recipe.
    pub fn delete_recipe(&self, id: Uuid) -> Result<(), ApplicationError> {
        self.automation.store.delete(id)
    }

    /// Adds the recipes of an exported document.
    pub fn import_recipes(&self, document: &str) -> Result<Vec<RecipeDto>, ApplicationError> {
        self.automation.store.import(document)
    }

    /// What a recipe would do, without changing anything.
    pub async fn preview_recipe(
        &self,
        request: RunRecipeRequestDto,
    ) -> Result<RecipePreviewDto, ApplicationError> {
        self.automation.preview(&request).await
    }

    /// Runs a recipe as ordinary operations.
    pub async fn run_recipe(
        &self,
        request: RunRecipeRequestDto,
    ) -> Result<RecipeRunDto, ApplicationError> {
        self.automation.run(request).await
    }

    /// Where a run is.
    pub fn get_recipe_run(&self, id: Uuid) -> Result<RecipeRunDto, ApplicationError> {
        self.automation.get_run(id)
    }

    /// Stops a run and its current operation.
    pub fn cancel_recipe_run(&self, id: Uuid) -> Result<(), ApplicationError> {
        self.automation.cancel_run(id)
    }
}
