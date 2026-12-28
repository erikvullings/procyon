//! Thin REST adapter for automation recipes (task 0167).

use axum::{
    Json,
    extract::{Extension, Path, State},
    http::StatusCode,
};
use fm_transport_dto::{
    ApplicationErrorDto, ImportRecipesRequestDto, RecipeBaseDto, RecipeDto, RecipePreviewDto,
    RecipeRunDto, RecipeStepDto, RunRecipeRequestDto,
};
use tower_http::request_id::RequestId;
use uuid::Uuid;

use crate::{
    error::{ApiError, extract_request_id, require_within_roots},
    state::AppState,
};

/// Everything a run would touch must be inside the accessible roots: what it works on and the
/// fixed folders the recipe names.
fn require_run_within_roots(
    state: &AppState,
    request: &RunRecipeRequestDto,
    correlation_id: Uuid,
) -> Result<(), ApiError> {
    let context = &request.context;
    let recipes = state
        .service
        .list_recipes()
        .map_err(|error| ApiError::new(error, correlation_id))?;
    let fixed = recipes
        .iter()
        .filter(|recipe| recipe.id == request.recipe_id)
        .flat_map(|recipe| &recipe.steps)
        .filter_map(|step| match step {
            RecipeStepDto::Move { target } | RecipeStepDto::Copy { target } => match &target.base {
                RecipeBaseDto::Folder { location } => Some(location),
                _ => None,
            },
            _ => None,
        });
    for location in context
        .selection
        .iter()
        .chain(&context.active)
        .chain(&context.opposite)
        .chain(context.folders.values())
        .chain(fixed)
    {
        require_within_roots(location, &state.accessible_roots, correlation_id)?;
    }
    Ok(())
}

#[utoipa::path(
    get,
    path = "/api/v1/recipes",
    operation_id = "listRecipes",
    responses((status = 200, description = "The stored recipes", body = Vec<RecipeDto>))
)]
pub(crate) async fn list_recipes(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
) -> Result<Json<Vec<RecipeDto>>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    state
        .service
        .list_recipes()
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    put,
    path = "/api/v1/recipes",
    operation_id = "saveRecipe",
    request_body = RecipeDto,
    responses(
        (status = 200, description = "The stored recipe", body = RecipeDto),
        (status = 400, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn save_recipe(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(recipe): Json<RecipeDto>,
) -> Result<Json<RecipeDto>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    state
        .service
        .save_recipe(recipe)
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    delete,
    path = "/api/v1/recipes/{recipeId}",
    operation_id = "deleteRecipe",
    params(("recipeId" = Uuid, Path, description = "The recipe")),
    responses((status = 204, description = "The recipe is gone"))
)]
pub(crate) async fn delete_recipe(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(recipe_id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    state
        .service
        .delete_recipe(recipe_id)
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/recipes/import",
    operation_id = "importRecipes",
    request_body = ImportRecipesRequestDto,
    responses(
        (status = 200, description = "The added recipes", body = Vec<RecipeDto>),
        (status = 400, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn import_recipes(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ImportRecipesRequestDto>,
) -> Result<Json<Vec<RecipeDto>>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    state
        .service
        .import_recipes(&request.document)
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/recipes/preview",
    operation_id = "previewRecipe",
    request_body = RunRecipeRequestDto,
    responses(
        (status = 200, description = "What each step would do", body = RecipePreviewDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 404, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn preview_recipe(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<RunRecipeRequestDto>,
) -> Result<Json<RecipePreviewDto>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    require_run_within_roots(&state, &request, correlation_id)?;
    state
        .service
        .preview_recipe(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/recipe-runs",
    operation_id = "runRecipe",
    request_body = RunRecipeRequestDto,
    responses(
        (status = 200, description = "The started run", body = RecipeRunDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn run_recipe(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<RunRecipeRequestDto>,
) -> Result<Json<RecipeRunDto>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    require_run_within_roots(&state, &request, correlation_id)?;
    state
        .service
        .run_recipe(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    get,
    path = "/api/v1/recipe-runs/{runId}",
    operation_id = "getRecipeRun",
    params(("runId" = Uuid, Path, description = "The run")),
    responses(
        (status = 200, description = "Where the run is", body = RecipeRunDto),
        (status = 404, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn get_recipe_run(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(run_id): Path<Uuid>,
) -> Result<Json<RecipeRunDto>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    state
        .service
        .get_recipe_run(run_id)
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    delete,
    path = "/api/v1/recipe-runs/{runId}",
    operation_id = "cancelRecipeRun",
    params(("runId" = Uuid, Path, description = "The run")),
    responses(
        (status = 204, description = "Cancellation asked for"),
        (status = 404, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn cancel_recipe_run(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(run_id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    state
        .service
        .cancel_recipe_run(run_id)
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, correlation_id))
}
