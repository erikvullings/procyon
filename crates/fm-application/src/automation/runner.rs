//! Preflight and execution of recipes (task 0167). Every change is an ordinary operation, so
//! conflicts, cancellation, progress, history and undo behave as for a manual action. There is no
//! rollback across steps.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use chrono::{DateTime, Utc};
use fm_domain::{EntryId, Location};
use fm_operations::UndoAction;
use fm_transport_dto::{
    ArchiveFormatDto, OperationConflictPolicyDto, OperationKindDto, OperationStateDto,
    PdfActionDto, RecipeConflictDto, RecipeContextDto, RecipeDto, RecipeFailurePolicyDto,
    RecipePlannedItemDto, RecipePlannedStepDto, RecipePreviewDto, RecipeProblemDto, RecipeRunDto,
    RecipeRunStateDto, RecipeStepDto, RunRecipeRequestDto, StartOperationRequestDto,
};
use fm_vfs::{EntryRef, ProviderCapabilities, ProviderRegistry};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::automation::RecipeStore;
use crate::automation::plan::{expand, problem, target_folders, valid_name};
use crate::error::ApplicationError;
use crate::media::image_codecs;
use crate::operations::operations_coordinator::OperationsCoordinator;

const MAX_ITEMS: usize = 10_000;
const MAX_REMEMBERED_RUNS: usize = 100;
const POLL: Duration = Duration::from_millis(50);

/// Something a step works on.
/// Whether an image or PDF step can read a file with this name.
fn accepts(step: &RecipeStepDto, name: &str) -> bool {
    let extension = name
        .rsplit_once('.')
        .map_or_else(String::new, |(_, extension)| extension.to_ascii_lowercase());
    let image = matches!(
        extension.as_str(),
        "jpg" | "jpeg" | "png" | "webp" | "gif" | "tif" | "tiff" | "bmp"
    );
    let heic = image_codecs::HEIC_AVAILABLE && matches!(extension.as_str(), "heic" | "heif");
    match step {
        RecipeStepDto::TransformImages { .. } => image || heic,
        RecipeStepDto::EditPdf { edit } if edit.action == PdfActionDto::ImagesToPdf => image,
        RecipeStepDto::EditPdf { .. } => extension == "pdf",
        _ => true,
    }
}

#[derive(Debug, Clone)]
struct Item {
    location: Location,
    modified: Option<DateTime<Utc>>,
}

impl Item {
    fn name(&self) -> String {
        self.location.name().unwrap_or_default()
    }
}

/// What one step will do, resolved against its items.
#[derive(Default)]
struct StepPlan {
    folders: Vec<Location>,
    requests: Vec<StartOperationRequestDto>,
    /// Item name and where it will be; `None` when only the operation can tell.
    items: Vec<(String, Option<Location>)>,
    /// Folders in which new results appear.
    output_folders: HashSet<Location>,
    /// Items the step leaves as they are.
    unchanged: Vec<Item>,
    confirmation: bool,
    problems: Vec<RecipeProblemDto>,
}

fn request(
    kind: OperationKindDto,
    sources: Vec<Location>,
    destination: Option<Location>,
    policy: RecipeConflictDto,
) -> StartOperationRequestDto {
    StartOperationRequestDto {
        operation_type: kind,
        sources: sources.into_iter().map(Into::into).collect(),
        destination: destination.map(Into::into),
        destinations: Vec::new(),
        conflict_policy: match policy {
            RecipeConflictDto::Ask => OperationConflictPolicyDto::Ask,
            RecipeConflictDto::Skip => OperationConflictPolicyDto::Skip,
            RecipeConflictDto::RenameNew => OperationConflictPolicyDto::RenameNew,
        },
        name: None,
        archive_format: None,
        archive_compression_level: None,
        archive_options: None,
        create_intermediate_directories: false,
        initial_content: None,
        source_url: None,
        skip_space_check: false,
        image_metadata_edit: None,
        photo_write_back: None,
        photo_culling: None,
        attribute_change: None,
        split_file: None,
        geo_transform: None,
        image_transform: None,
        pdf_edit: None,
        audio_tag_edit: None,
        comic_compression: None,
        git_commit: None,
        symlink_policy: Default::default(),
        permanent_delete_confirmed: false,
        override_read_only: false,
        link: None,
        verify_transfer: false,
        keep_modified_times: None,
        keep_windows_metadata: None,
        allow_partial: false,
    }
}

struct Run {
    dto: RecipeRunDto,
    cancel: CancellationToken,
    /// The rule that asked for this run.
    origin: Option<String>,
    produced: Vec<Location>,
}

struct Engine {
    operations: Arc<OperationsCoordinator>,
    providers: ProviderRegistry,
    runs: Mutex<HashMap<Uuid, Run>>,
}

pub(crate) struct AutomationCoordinator {
    pub(crate) store: RecipeStore,
    engine: Arc<Engine>,
}

impl Engine {
    fn writable(&self, folder: &Location) -> Result<(), RecipeProblemDto> {
        self.providers
            .resolve(folder)
            .and_then(|provider| provider.capabilities_for(folder))
            .and_then(|capabilities| capabilities.require(ProviderCapabilities::WRITE))
            .map_err(|_| problem("notWritable", folder.name().unwrap_or_default()))
    }

    async fn inspect(&self, location: &Location) -> Option<fm_domain::EntrySummary> {
        let provider = self.providers.resolve(location).ok()?;
        provider
            .inspect(
                &EntryRef {
                    id: EntryId::new(),
                    location: location.clone(),
                },
                CancellationToken::new(),
            )
            .await
            .ok()
    }

    async fn items(&self, context: &RecipeContextDto) -> Result<Vec<Item>, ApplicationError> {
        if context.selection.is_empty() || context.selection.len() > MAX_ITEMS {
            return Err(ApplicationError::InvalidRequest(
                "a recipe needs between 1 and 10000 selected items".into(),
            ));
        }
        let mut items = Vec::with_capacity(context.selection.len());
        for location in &context.selection {
            let location = Location::from(location.clone());
            let summary = self
                .inspect(&location)
                .await
                .ok_or(ApplicationError::NotFound)?;
            items.push(Item {
                location,
                modified: summary.modified_at,
            });
        }
        Ok(items)
    }

    /// Resolves one step. `exact` is false once earlier results cannot be predicted.
    fn plan_step(
        &self,
        step: &RecipeStepDto,
        items: &[Item],
        recipe: &RecipeDto,
        context: &RecipeContextDto,
        exact: bool,
    ) -> StepPlan {
        let policy = recipe.conflict_policy;
        let mut plan = StepPlan::default();
        if items.is_empty() {
            return plan;
        }
        let known = |location: Location| exact.then_some(location);
        let sources: Vec<Location> = items.iter().map(|item| item.location.clone()).collect();
        match step {
            RecipeStepDto::Rename { template } => {
                let mut renamed = Vec::new();
                let mut destinations = Vec::new();
                let mut taken = HashSet::new();
                for (index, item) in items.iter().enumerate() {
                    let name = expand(template, &item.name(), item.modified, index + 1);
                    let destination = item
                        .location
                        .parent()
                        .ok()
                        .flatten()
                        .filter(|_| valid_name(&name))
                        .and_then(|parent| Some((parent.join(&name).ok()?, parent)));
                    let Some((destination, parent)) = destination else {
                        plan.problems.push(problem("invalidName", name));
                        continue;
                    };
                    if let Err(problem) = self.writable(&parent) {
                        plan.problems.push(problem);
                    }
                    if !taken.insert(destination.clone()) && exact {
                        plan.problems.push(problem("duplicateName", &name));
                    }
                    plan.items.push((item.name(), known(destination.clone())));
                    if destination == item.location {
                        plan.unchanged.push(item.clone());
                    } else {
                        plan.output_folders.insert(parent);
                        renamed.push(item.location.clone());
                        destinations.push(destination.into());
                    }
                }
                if !renamed.is_empty() {
                    let mut rename = request(OperationKindDto::Rename, renamed, None, policy);
                    rename.destinations = destinations;
                    plan.requests.push(rename);
                }
            }
            RecipeStepDto::Move { target } | RecipeStepDto::Copy { target } => {
                let moving = matches!(step, RecipeStepDto::Move { .. });
                let mut groups: BTreeMap<String, (Location, Vec<Location>)> = BTreeMap::new();
                let mut folders = Vec::new();
                for (index, item) in items.iter().enumerate() {
                    let resolved =
                        target_folders(target, &item.location, item.modified, index + 1, context);
                    let (folder, below) = match resolved {
                        Ok(resolved) => resolved,
                        Err(problem) => {
                            plan.problems.push(problem);
                            continue;
                        }
                    };
                    // The base must be writable; the folders below it may not exist yet.
                    let base = below
                        .first()
                        .and_then(|first| first.parent().ok().flatten())
                        .unwrap_or_else(|| folder.clone());
                    if let Err(problem) = self.writable(&base) {
                        plan.problems.push(problem);
                    }
                    for below in below {
                        if !folders.contains(&below) {
                            folders.push(below);
                        }
                    }
                    let destination = folder.join(&item.name()).ok();
                    plan.items
                        .push((item.name(), destination.clone().and_then(known)));
                    if moving && item.location.parent().ok().flatten() == Some(folder.clone()) {
                        plan.unchanged.push(item.clone());
                        continue;
                    }
                    plan.output_folders.insert(folder.clone());
                    groups
                        .entry(folder.uri.clone())
                        .or_insert_with(|| (folder, Vec::new()))
                        .1
                        .push(item.location.clone());
                }
                plan.folders = folders;
                let kind = if moving {
                    OperationKindDto::Move
                } else {
                    OperationKindDto::Copy
                };
                plan.requests = groups
                    .into_values()
                    .map(|(folder, sources)| request(kind, sources, Some(folder), policy))
                    .collect();
            }
            RecipeStepDto::Trash => {
                plan.confirmation = true;
                plan.items = items.iter().map(|item| (item.name(), None)).collect();
                plan.requests
                    .push(request(OperationKindDto::Trash, sources, None, policy));
            }
            RecipeStepDto::Compress { name } => {
                let first = &items[0];
                let mut name = expand(name, &first.name(), first.modified, 1);
                if !name.to_ascii_lowercase().ends_with(".zip") {
                    name.push_str(".zip");
                }
                let folder = first.location.parent().ok().flatten();
                let archive = folder.as_ref().and_then(|folder| folder.join(&name).ok());
                match (folder, archive) {
                    (Some(folder), Some(archive)) if valid_name(&name) => {
                        if let Err(problem) = self.writable(&folder) {
                            plan.problems.push(problem);
                        }
                        plan.items = items
                            .iter()
                            .map(|item| (item.name(), known(archive.clone())))
                            .collect();
                        plan.output_folders.insert(folder);
                        let mut compress = request(
                            OperationKindDto::CreateArchive,
                            sources,
                            Some(archive),
                            policy,
                        );
                        compress.archive_format = Some(ArchiveFormatDto::Zip);
                        plan.requests.push(compress);
                    }
                    _ => plan.problems.push(problem("invalidName", name)),
                }
            }
            RecipeStepDto::TransformImages { .. } | RecipeStepDto::EditPdf { .. } => {
                for item in items {
                    if let Some(folder) = item.location.parent().ok().flatten() {
                        if let Err(problem) = self.writable(&folder) {
                            plan.problems.push(problem);
                        }
                        plan.output_folders.insert(folder);
                    }
                    if !accepts(step, &item.name()) {
                        plan.problems.push(problem("wrongType", item.name()));
                    }
                    plan.items.push((item.name(), None));
                }
                let mut produce = match step {
                    RecipeStepDto::TransformImages { transform } => {
                        let mut produce =
                            request(OperationKindDto::TransformImages, sources, None, policy);
                        produce.image_transform = Some(transform.clone());
                        produce
                    }
                    _ => request(OperationKindDto::EditPdf, sources, None, policy),
                };
                if let RecipeStepDto::EditPdf { edit } = step {
                    produce.pdf_edit = Some(edit.clone());
                }
                plan.requests.push(produce);
            }
        }
        plan.problems.dedup();
        plan
    }

    async fn preview(
        &self,
        recipe: &RecipeDto,
        context: &RecipeContextDto,
    ) -> Result<RecipePreviewDto, ApplicationError> {
        let mut items = self.items(context).await?;
        let mut exact = true;
        let mut steps = Vec::with_capacity(recipe.steps.len());
        for step in &recipe.steps {
            let plan = self.plan_step(step, &items, recipe, context, exact);
            // Later steps work on the predicted results.
            let predicted: Vec<Item> = items
                .iter()
                .zip(&plan.items)
                .map(|(item, (_, to))| Item {
                    location: to.clone().unwrap_or_else(|| item.location.clone()),
                    modified: item.modified,
                })
                .collect();
            match step {
                RecipeStepDto::Trash => items.clear(),
                RecipeStepDto::Compress { .. } => items = predicted.into_iter().take(1).collect(),
                RecipeStepDto::TransformImages { .. } | RecipeStepDto::EditPdf { .. } => {
                    exact = false;
                }
                _ => items = predicted,
            }
            steps.push(RecipePlannedStepDto {
                items: plan
                    .items
                    .into_iter()
                    .map(|(from, to)| RecipePlannedItemDto {
                        from,
                        to: to.map(Into::into),
                    })
                    .collect(),
                requires_confirmation: plan.confirmation,
                problems: plan.problems,
            });
        }
        let runnable = steps.iter().all(|step| step.problems.is_empty());
        Ok(RecipePreviewDto { steps, runnable })
    }

    fn update(&self, id: Uuid, change: impl FnOnce(&mut RecipeRunDto)) {
        if let Some(run) = self
            .runs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_mut(&id)
        {
            change(&mut run.dto);
        }
    }

    /// Starts an operation and waits for it, passing on a cancellation of the run.
    fn origin(&self, run: Uuid) -> Option<String> {
        self.runs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&run)
            .and_then(|run| run.origin.clone())
    }

    fn produced_by(&self, run: Uuid, items: &[Item]) {
        if let Some(run) = self
            .runs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_mut(&run)
        {
            run.produced
                .extend(items.iter().map(|item| item.location.clone()));
        }
    }

    async fn operate(
        &self,
        run: Uuid,
        request: StartOperationRequestDto,
        cancel: &CancellationToken,
    ) -> Result<fm_transport_dto::OperationDto, RecipeProblemDto> {
        let started = self
            .operations
            .start(request, None)
            .map_err(|error| problem("notStarted", error.to_string()))?;
        self.update(run, |dto| dto.operations.push(started.id));
        if let Some(origin) = self.origin(run) {
            self.operations.set_origin(started.id.into(), origin);
        }
        let id = started.id.into();
        let mut cancelled = false;
        loop {
            let operation = self
                .operations
                .get(id)
                .map_err(|error| problem("notStarted", error.to_string()))?;
            if matches!(
                operation.state,
                OperationStateDto::Completed
                    | OperationStateDto::CompletedWithWarnings
                    | OperationStateDto::Failed
                    | OperationStateDto::Cancelled
                    | OperationStateDto::Interrupted
            ) {
                return Ok(operation);
            }
            if cancel.is_cancelled() && !cancelled {
                cancelled = true;
                let _ = self.operations.cancel(id);
            }
            tokio::time::sleep(POLL).await;
        }
    }

    /// What an operation produced, from the evidence it recorded for undo.
    async fn outputs(
        &self,
        operation: &fm_transport_dto::OperationDto,
        folders: &HashSet<Location>,
        predicted: &[(String, Option<Location>)],
    ) -> Vec<Location> {
        let mut outputs = Vec::new();
        match self.operations.undo_actions(operation.id.into()) {
            Some(actions) => {
                for action in actions {
                    match action {
                        UndoAction::MoveBack { current, .. } => {
                            outputs.push(current.entry.location);
                        }
                        UndoAction::CrossProviderMoveBack { current_root, .. } => {
                            outputs.push(current_root.entry.location);
                        }
                        UndoAction::RestoreNoteRename { current, .. } => {
                            outputs.push(current.entry.location);
                        }
                        UndoAction::RestoreRenamed { created, .. } => {
                            outputs.push(created.entry.location);
                        }
                        // A copied folder lists its contents too; only the folder itself counts.
                        UndoAction::RemoveCreated { entries } => outputs.extend(
                            entries
                                .into_iter()
                                .map(|entry| entry.entry.location)
                                .filter(|location| {
                                    location
                                        .parent()
                                        .ok()
                                        .flatten()
                                        .is_some_and(|parent| folders.contains(&parent))
                                }),
                        ),
                        // Changes to existing entries produce nothing new.
                        UndoAction::TruncateBack { .. }
                        | UndoAction::RestoreContent { .. }
                        | UndoAction::RestoreAttributes { .. }
                        | UndoAction::RestoreXmpProperties { .. }
                        | UndoAction::RestoreTrash { .. } => {}
                    }
                }
            }
            // No evidence: take the predicted places that now exist.
            None if operation.state == OperationStateDto::Completed => {
                let sources: HashSet<String> = operation
                    .sources
                    .iter()
                    .filter_map(|source| Location::from(source.location.clone()).name().ok())
                    .collect();
                for (from, to) in predicted {
                    if let Some(to) = to
                        && sources.contains(from)
                        && self.inspect(to).await.is_some()
                    {
                        outputs.push(to.clone());
                    }
                }
            }
            None => {}
        }
        let mut seen = HashSet::new();
        outputs.retain(|location| seen.insert(location.clone()));
        outputs
    }

    /// Creates the folders of a step that are not there yet, outermost first.
    async fn create_folders(
        &self,
        run: Uuid,
        folders: &[Location],
        cancel: &CancellationToken,
    ) -> Result<(), RecipeProblemDto> {
        for folder in folders {
            if self.inspect(folder).await.is_some() {
                continue;
            }
            let name = folder.name().unwrap_or_default();
            let parent = folder.parent().ok().flatten();
            let mut create = request(
                OperationKindDto::CreateDirectory,
                Vec::new(),
                parent,
                RecipeConflictDto::Skip,
            );
            create.name = Some(name.clone());
            let operation = self.operate(run, create, cancel).await?;
            if operation.state != OperationStateDto::Completed {
                return Err(problem("folderNotCreated", name));
            }
        }
        Ok(())
    }

    async fn execute(
        &self,
        run: Uuid,
        recipe: RecipeDto,
        context: RecipeContextDto,
        mut items: Vec<Item>,
        cancel: CancellationToken,
    ) -> Result<(), RecipeProblemDto> {
        for (index, step) in recipe.steps.iter().enumerate() {
            if cancel.is_cancelled() || items.is_empty() {
                break;
            }
            self.update(run, |dto| {
                dto.step = u32::try_from(index).unwrap_or(u32::MAX);
            });
            let plan = self.plan_step(step, &items, &recipe, &context, true);
            if let Some(problem) = plan.problems.into_iter().next() {
                return Err(problem);
            }
            self.create_folders(run, &plan.folders, &cancel).await?;
            let mut next: Vec<Item> = plan.unchanged;
            for request in plan.requests {
                if cancel.is_cancelled() {
                    break;
                }
                let operation = self.operate(run, request, &cancel).await?;
                if operation.state == OperationStateDto::Cancelled {
                    cancel.cancel();
                    break;
                }
                // A result that lost something was still made.
                let incomplete = operation.state != OperationStateDto::Completed
                    && !(operation.state == OperationStateDto::CompletedWithWarnings
                        && operation.errors.iter().all(|error| {
                            error.code.as_deref()
                                == Some(fm_operations::codes::entry_error::IMAGE_WRITTEN_WITH_LOSS)
                        }));
                if incomplete && recipe.on_failure == RecipeFailurePolicyDto::Stop {
                    return Err(problem("stepFailed", ""));
                }
                for location in self
                    .outputs(&operation, &plan.output_folders, &plan.items)
                    .await
                {
                    let modified = self
                        .inspect(&location)
                        .await
                        .and_then(|summary| summary.modified_at);
                    next.push(Item { location, modified });
                }
            }
            self.produced_by(run, &next);
            items = next;
        }
        Ok(())
    }
}

impl AutomationCoordinator {
    pub(crate) fn new(
        store: RecipeStore,
        operations: Arc<OperationsCoordinator>,
        providers: ProviderRegistry,
    ) -> Self {
        Self {
            store,
            engine: Arc::new(Engine {
                operations,
                providers,
                runs: Mutex::new(HashMap::new()),
            }),
        }
    }

    fn recipe(&self, id: Uuid) -> Result<RecipeDto, ApplicationError> {
        self.store
            .list()?
            .into_iter()
            .find(|recipe| recipe.id == id)
            .ok_or(ApplicationError::NotFound)
    }

    pub(crate) async fn preview(
        &self,
        request: &RunRecipeRequestDto,
    ) -> Result<RecipePreviewDto, ApplicationError> {
        let recipe = self.recipe(request.recipe_id)?;
        self.engine.preview(&recipe, &request.context).await
    }

    /// Starts a run after the preflight of every step has passed.
    pub(crate) async fn run(
        &self,
        request: RunRecipeRequestDto,
    ) -> Result<RecipeRunDto, ApplicationError> {
        let recipe = self.recipe(request.recipe_id)?;
        self.start(recipe, request.context, request.confirmed, None)
            .await
    }

    /// Runs `recipe`; `origin` names the rule that asked, for the operation centre.
    pub(crate) async fn start(
        &self,
        recipe: RecipeDto,
        context: RecipeContextDto,
        confirmed: bool,
        origin: Option<String>,
    ) -> Result<RecipeRunDto, ApplicationError> {
        let preview = self.engine.preview(&recipe, &context).await?;
        if let Some(problem) = preview.steps.iter().flat_map(|step| &step.problems).next() {
            return Err(ApplicationError::InvalidRequest(format!(
                "the recipe cannot run: {} {}",
                problem.code, problem.subject
            )));
        }
        if !confirmed && preview.steps.iter().any(|step| step.requires_confirmation) {
            return Err(ApplicationError::InvalidRequest(
                "the recipe needs to be confirmed".into(),
            ));
        }
        let items = self.engine.items(&context).await?;
        let dto = RecipeRunDto {
            id: Uuid::new_v4(),
            name: recipe.name.clone(),
            state: RecipeRunStateDto::Running,
            step: 0,
            steps: u32::try_from(recipe.steps.len()).unwrap_or(u32::MAX),
            operations: Vec::new(),
            problem: None,
        };
        let cancel = CancellationToken::new();
        {
            let mut runs = self
                .engine
                .runs
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if runs.len() >= MAX_REMEMBERED_RUNS {
                runs.retain(|_, run| run.dto.state == RecipeRunStateDto::Running);
            }
            runs.insert(
                dto.id,
                Run {
                    dto: dto.clone(),
                    cancel: cancel.clone(),
                    origin,
                    produced: Vec::new(),
                },
            );
        }
        let (engine, id) = (Arc::clone(&self.engine), dto.id);
        tokio::spawn(async move {
            let result = engine
                .execute(id, recipe, context, items, cancel.clone())
                .await;
            engine.update(id, |dto| {
                dto.state = match result {
                    _ if cancel.is_cancelled() => RecipeRunStateDto::Cancelled,
                    Ok(()) => RecipeRunStateDto::Completed,
                    Err(problem) => {
                        dto.problem = Some(problem);
                        RecipeRunStateDto::Failed
                    }
                };
            });
        });
        Ok(dto)
    }

    pub(crate) fn list(&self) -> Result<Vec<RecipeDto>, ApplicationError> {
        self.store.list()
    }

    pub(crate) async fn preview_recipe(
        &self,
        recipe: RecipeDto,
        context: &RecipeContextDto,
    ) -> Result<RecipePreviewDto, ApplicationError> {
        self.engine.preview(&recipe, context).await
    }

    /// Everything a run's steps left behind, for loop protection.
    pub(crate) fn produced(&self, id: Uuid) -> Vec<Location> {
        self.engine
            .runs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&id)
            .map(|run| run.produced.clone())
            .unwrap_or_default()
    }

    /// What a finished operation created or moved into place.
    pub(crate) async fn operation_outputs(
        &self,
        operation: &fm_transport_dto::OperationDto,
    ) -> Vec<Location> {
        let folders = operation
            .destination
            .iter()
            .map(|location| Location::from(location.clone()))
            .collect();
        self.engine.outputs(operation, &folders, &[]).await
    }

    pub(crate) async fn inspect(&self, location: &Location) -> Option<fm_domain::EntrySummary> {
        self.engine.inspect(location).await
    }

    pub(crate) fn get_run(&self, id: Uuid) -> Result<RecipeRunDto, ApplicationError> {
        self.engine
            .runs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&id)
            .map(|run| run.dto.clone())
            .ok_or(ApplicationError::NotFound)
    }

    pub(crate) fn cancel_run(&self, id: Uuid) -> Result<(), ApplicationError> {
        self.engine
            .runs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&id)
            .map(|run| run.cancel.cancel())
            .ok_or(ApplicationError::NotFound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_steps_take_heic_only_where_it_can_be_read() {
        let step = RecipeStepDto::TransformImages {
            transform: serde_json::from_str(r#"{"quality":80}"#).expect("transform"),
        };

        assert!(accepts(&step, "a.JPG"));
        assert!(!accepts(&step, "a.avif"));
        assert_eq!(accepts(&step, "a.HEIC"), cfg!(target_os = "macos"));
    }
}
