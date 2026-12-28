//! Watches for each enabled rule's trigger and runs its recipe on the files that match. Driven by
//! [`RuleEngine::tick`], so the clock is the caller's.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

use chrono::{DateTime, Duration, Local, Utc};
use fm_domain::{EntryKind, EntrySummary, Location};
use fm_platform::PlatformAdapter;
use fm_transport_dto::{
    AutomationRuleDto, GetFileTagsRequestDto, LocationDto, OperationDto, OperationKindDto,
    OperationStateDto, ReadImageSummariesRequestDto, RecipeBaseDto, RecipeContextDto, RecipeDto,
    RecipeRunStateDto, RecipeStepDto, RuleActivityDto, RuleDryRunDto, RuleTriggerDto,
};
use fm_vfs::{ChangeTracking, ListOptions, ProviderRegistry};
use futures::StreamExt as _;
use tokio::sync::Mutex;
use tokio_util::sync::{CancellationToken, DropGuard};
use uuid::Uuid;

use crate::automation::AutomationCoordinator;
use crate::automation::conditions::{self, FileFacts};
use crate::automation::rules::{RuleStore, trashes, validate};
use crate::automation::triggers::{LoopGuard, Settler, Version, next_fire};
use crate::error::ApplicationError;
use crate::files::file_tags::FileTagStore;
use crate::operations::operations_coordinator::OperationsCoordinator;

/// A watched folder is listed again at least this often, in case a change went unnoticed.
fn rescan_interval() -> Duration {
    Duration::seconds(30)
}
const MAX_ENTRIES: usize = 10_000;
const MAX_DEPTH: usize = 8;
const SUMMARY_BATCH: usize = 64;
const TAG_BATCH: usize = 5_000;

/// Set by the provider's watcher; dropping it stops watching.
struct Watch {
    dirty: Arc<AtomicBool>,
    _cancel: DropGuard,
}

/// A recipe run a rule started and has not yet seen end.
struct Running {
    run: Uuid,
    files: Vec<Location>,
}

/// What is remembered about an enabled rule between ticks.
struct Runtime {
    rule: AutomationRuleDto,
    settler: Settler,
    guard: LoopGuard,
    watch: Option<Watch>,
    scanned: Option<DateTime<Utc>>,
    next_fire: Option<DateTime<Utc>>,
    volume_present: Option<bool>,
    seen_operations: Option<HashSet<Uuid>>,
    running: Option<Running>,
    /// Whether the rule was already there when the engine started, so it may catch up.
    at_start: bool,
}

impl Runtime {
    fn new(rule: AutomationRuleDto, at_start: bool) -> Self {
        Self {
            rule,
            settler: Settler::default(),
            guard: LoopGuard::default(),
            watch: None,
            scanned: None,
            next_fire: None,
            volume_present: None,
            seen_operations: None,
            running: None,
            at_start,
        }
    }
}

/// Which locations the host lets rules read and write.
type Access = Arc<dyn Fn(&LocationDto) -> bool + Send + Sync>;

pub(crate) struct RuleEngine {
    pub(crate) store: RuleStore,
    automation: Arc<AutomationCoordinator>,
    providers: ProviderRegistry,
    operations: Arc<OperationsCoordinator>,
    platform: Arc<dyn PlatformAdapter>,
    file_tags: Arc<FileTagStore>,
    runtime: Mutex<HashMap<Uuid, Runtime>>,
    access: RwLock<Option<Access>>,
    ticked: AtomicBool,
}

impl RuleEngine {
    pub(crate) fn new(
        store: RuleStore,
        automation: Arc<AutomationCoordinator>,
        providers: ProviderRegistry,
        operations: Arc<OperationsCoordinator>,
        platform: Arc<dyn PlatformAdapter>,
        file_tags: Arc<FileTagStore>,
    ) -> Self {
        Self {
            store,
            automation,
            providers,
            operations,
            platform,
            file_tags,
            runtime: Mutex::new(HashMap::new()),
            access: RwLock::new(None),
            ticked: AtomicBool::new(false),
        }
    }

    pub(crate) fn set_access(&self, access: Access) {
        *self.access.write().unwrap_or_else(PoisonError::into_inner) = Some(access);
    }

    /// Without a host policy everything the providers reach is allowed.
    fn allowed(&self, location: &Location) -> bool {
        self.access
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_none_or(|access| access(&location.clone().into()))
    }

    /// Checks what a run would touch: its files and the fixed folders its recipe names.
    fn check_access(&self, recipe: &RecipeDto, files: &[Location]) -> Result<(), ApplicationError> {
        let fixed = recipe.steps.iter().filter_map(|step| match step {
            RecipeStepDto::Move { target } | RecipeStepDto::Copy { target } => match &target.base {
                RecipeBaseDto::Folder { location } => Some(Location::from(location.clone())),
                _ => None,
            },
            _ => None,
        });
        if files
            .iter()
            .cloned()
            .chain(fixed)
            .all(|location| self.allowed(&location))
        {
            Ok(())
        } else {
            Err(ApplicationError::PermissionDenied)
        }
    }

    pub(crate) fn save(
        &self,
        rule: AutomationRuleDto,
    ) -> Result<AutomationRuleDto, ApplicationError> {
        self.store.save(rule, &self.automation.list()?)
    }

    pub(crate) fn import(
        &self,
        document: &str,
    ) -> Result<Vec<AutomationRuleDto>, ApplicationError> {
        self.store.import(document, &self.automation.list()?)
    }

    /// What the rule would do with what its folder or volume holds now. Changes nothing.
    pub(crate) async fn dry_run(
        &self,
        rule: AutomationRuleDto,
    ) -> Result<RuleDryRunDto, ApplicationError> {
        let recipes = self.automation.list()?;
        let rule = validate(
            AutomationRuleDto {
                enabled: false,
                ..rule
            },
            &recipes,
        )?;
        let recipe = recipe_of(&recipes, &rule)?;
        let entries = match &rule.trigger {
            RuleTriggerDto::Folder {
                folder,
                include_subfolders,
            } => {
                let mut entries = self
                    .list_folder(&folder.clone().into(), *include_subfolders)
                    .await?;
                // As in a real run, folders do not count when their contents are watched.
                entries
                    .retain(|entry| !(*include_subfolders && entry.kind == EntryKind::Directory));
                entries
            }
            RuleTriggerDto::Schedule { folder, .. } => {
                self.list_folder(&folder.clone().into(), false).await?
            }
            RuleTriggerDto::VolumeMounted { volume } => match self.volume_root(volume).await {
                Some(root) => self.list_folder(&root, false).await?,
                None => Vec::new(),
            },
            // There is nothing to look at until an operation has finished.
            RuleTriggerDto::OperationCompleted { .. } => Vec::new(),
        };
        let files = self.matching(&rule, entries, Utc::now()).await;
        let preview = if files.is_empty() {
            None
        } else {
            self.check_access(&recipe, &files)?;
            let context = context(&rule, &files);
            Some(self.automation.preview_recipe(recipe, &context).await?)
        };
        Ok(RuleDryRunDto {
            files: files.into_iter().map(Into::into).collect(),
            preview,
        })
    }

    /// Looks at every enabled rule once.
    pub(crate) async fn tick(&self, now: DateTime<Utc>) {
        let rules = match self.store.list() {
            Ok(rules) => rules,
            Err(error) => {
                tracing::warn!(%error, "could not read the automation rules");
                return;
            }
        };
        let mut runtime = self.runtime.lock().await;
        let active: HashMap<Uuid, AutomationRuleDto> = rules
            .into_iter()
            .filter(|rule| rule.enabled && rule.paused_reason.is_none())
            .map(|rule| (rule.id, rule))
            .collect();
        let at_start = !self.ticked.swap(true, Ordering::AcqRel);
        runtime.retain(|id, state| active.get(id) == Some(&state.rule) || state.running.is_some());
        let listed: HashSet<Uuid> = active.keys().copied().collect();
        for (id, rule) in active {
            let state = runtime
                .entry(id)
                .or_insert_with(|| Runtime::new(rule, at_start));
            self.evaluate(state, now).await;
        }
        // A rule switched off during its run still gets that run recorded.
        for (id, state) in runtime.iter_mut() {
            if state.running.is_some() && !listed.contains(id) {
                self.finish(state, now);
            }
        }
    }

    async fn evaluate(&self, state: &mut Runtime, now: DateTime<Utc>) {
        if !self.finish(state, now) {
            return;
        }
        let rule = state.rule.clone();
        match &rule.trigger {
            RuleTriggerDto::Folder {
                folder,
                include_subfolders,
            } => {
                self.folder_trigger(state, &folder.clone().into(), *include_subfolders, now)
                    .await;
            }
            RuleTriggerDto::Schedule { folder, schedule } => {
                let due = |after: DateTime<Utc>| {
                    next_fire(schedule, &after.with_timezone(&Local))
                        .map(|at| at.with_timezone(&Utc))
                };
                let next = match state.next_fire {
                    Some(next) => Some(next),
                    None => {
                        let last = self.store.last_fired(rule.id);
                        if last.is_none() {
                            self.store.set_last_fired(rule.id, now);
                        }
                        // A time missed while Procyon was closed is made up once, if asked.
                        match last.and_then(due) {
                            Some(missed) if missed <= now && rule.catch_up && state.at_start => {
                                Some(now)
                            }
                            _ => due(now),
                        }
                    }
                };
                state.next_fire = next;
                if next.is_some_and(|next| next <= now) {
                    state.next_fire = due(now);
                    self.store.set_last_fired(rule.id, now);
                    self.fire_folder(state, &folder.clone().into(), now).await;
                }
            }
            RuleTriggerDto::VolumeMounted { volume } => {
                let root = self.volume_root(volume).await;
                let before = state.volume_present.replace(root.is_some());
                let appeared = match before {
                    Some(present) => !present,
                    None => rule.catch_up && state.at_start,
                };
                if let Some(root) = root
                    && appeared
                {
                    self.fire_folder(state, &root, now).await;
                }
            }
            RuleTriggerDto::OperationCompleted { kind } => {
                self.operation_trigger(state, *kind, now).await;
            }
        }
    }

    /// Records a finished run; false while one is still going.
    fn finish(&self, state: &mut Runtime, now: DateTime<Utc>) -> bool {
        let Some(running) = &state.running else {
            return true;
        };
        let run = self.automation.get_run(running.run).ok();
        if run
            .as_ref()
            .is_some_and(|run| run.state == RecipeRunStateDto::Running)
        {
            return false;
        }
        for location in self.automation.produced(running.run) {
            state.guard.wrote(location, now);
        }
        let outcome = match run.as_ref().map(|run| run.state) {
            Some(RecipeRunStateDto::Completed) => "completed",
            Some(RecipeRunStateDto::Cancelled) => "cancelled",
            _ => "failed",
        };
        self.record(
            state,
            now,
            running.files.clone(),
            run.as_ref().map(|run| run.operations.clone()),
            outcome,
            run.and_then(|run| run.problem)
                .map(|problem| format!("{} {}", problem.code, problem.subject)),
        );
        state.running = None;
        true
    }

    fn record(
        &self,
        state: &Runtime,
        now: DateTime<Utc>,
        files: Vec<Location>,
        operations: Option<Vec<Uuid>>,
        outcome: &str,
        detail: Option<String>,
    ) {
        self.store.record(RuleActivityDto {
            rule_id: state.rule.id,
            rule_name: state.rule.name.clone(),
            at: now,
            files: files.into_iter().map(Into::into).collect(),
            operations: operations.unwrap_or_default(),
            outcome: outcome.to_owned(),
            detail,
        });
    }

    async fn folder_trigger(
        &self,
        state: &mut Runtime,
        folder: &Location,
        subfolders: bool,
        now: DateTime<Utc>,
    ) {
        if state.watch.is_none() {
            state.watch = self.watch(folder).await;
        }
        let dirty = state
            .watch
            .as_ref()
            .is_some_and(|watch| watch.dirty.swap(false, Ordering::AcqRel));
        let due = state
            .scanned
            .is_none_or(|scanned| now - scanned >= rescan_interval());
        if !(dirty || due || state.settler.pending()) {
            return;
        }
        let entries = match self.list_folder(folder, subfolders).await {
            Ok(entries) => entries,
            Err(error) => {
                tracing::debug!(%error, "could not list a watched folder");
                return;
            }
        };
        state.scanned = Some(now);
        let versions: Vec<(Location, Version)> = entries
            .iter()
            // With subfolders, a folder's own date changes with every file in it.
            .filter(|entry| !(subfolders && entry.kind == EntryKind::Directory))
            .map(|entry| {
                let version = Version {
                    size: entry.size,
                    modified: entry.modified_at,
                };
                (entry.location.clone(), version)
            })
            .collect();
        let settled: HashSet<Location> = state
            .settler
            .observe(&versions, now)
            .into_iter()
            .filter(|location| !state.guard.is_own(location, now))
            .collect();
        if settled.is_empty() {
            return;
        }
        let entries = entries
            .into_iter()
            .filter(|entry| settled.contains(&entry.location))
            .collect();
        let files = self.matching(&state.rule, entries, now).await;
        self.fire(state, files, now).await;
    }

    async fn operation_trigger(
        &self,
        state: &mut Runtime,
        kind: OperationKindDto,
        now: DateTime<Utc>,
    ) {
        let completed: Vec<OperationDto> = self
            .operations
            .list()
            .into_iter()
            .filter(|operation| {
                operation.operation_type == kind
                    && operation.state == OperationStateDto::Completed
                    // What rules did themselves does not set rules off.
                    && operation.origin.is_none()
            })
            .collect();
        let ids = completed.iter().map(|operation| operation.id).collect();
        let Some(seen) = state.seen_operations.replace(ids) else {
            return;
        };
        let mut produced = Vec::new();
        for operation in completed {
            if !seen.contains(&operation.id) {
                produced.extend(self.automation.operation_outputs(&operation).await);
            }
        }
        if produced.is_empty() {
            return;
        }
        let mut entries = Vec::with_capacity(produced.len());
        for location in produced {
            entries.extend(self.automation.inspect(&location).await);
        }
        let files = self.matching(&state.rule, entries, now).await;
        self.fire(state, files, now).await;
    }

    async fn fire_folder(&self, state: &mut Runtime, folder: &Location, now: DateTime<Utc>) {
        match self.list_folder(folder, false).await {
            Ok(entries) => {
                let files = self.matching(&state.rule, entries, now).await;
                self.fire(state, files, now).await;
            }
            Err(error) => {
                self.record(
                    state,
                    now,
                    Vec::new(),
                    None,
                    "notStarted",
                    Some(error.to_string()),
                );
            }
        }
    }

    async fn fire(&self, state: &mut Runtime, files: Vec<Location>, now: DateTime<Utc>) {
        if files.is_empty() {
            return;
        }
        if !state.guard.fire(now) {
            if let Err(error) = self.store.pause(state.rule.id, "tooOften") {
                tracing::warn!(%error, "could not pause a runaway rule");
            }
            self.record(
                state,
                now,
                files,
                None,
                "notStarted",
                Some("tooOften".into()),
            );
            return;
        }
        let started = async {
            let recipes = self.automation.list()?;
            let mut recipe = recipe_of(&recipes, &state.rule)?;
            if trashes(&recipe) && !state.rule.allow_trash {
                return Err(ApplicationError::InvalidRequest(
                    "the rule may not move files to the trash".into(),
                ));
            }
            recipe.conflict_policy = state.rule.conflict_policy;
            self.check_access(&recipe, &files)?;
            let context = context(&state.rule, &files);
            let origin = Some(state.rule.name.clone());
            self.automation
                .start(recipe, context, state.rule.allow_trash, origin)
                .await
        };
        match started.await {
            Ok(run) => state.running = Some(Running { run: run.id, files }),
            Err(error) => {
                self.record(
                    state,
                    now,
                    files,
                    None,
                    "notStarted",
                    Some(error.to_string()),
                );
            }
        }
    }

    async fn watch(&self, folder: &Location) -> Option<Watch> {
        let provider = self.providers.resolve(folder).ok()?;
        if matches!(provider.change_tracking(), ChangeTracking::Unsupported) {
            return None;
        }
        let cancel = CancellationToken::new();
        let mut changes = provider.watch(folder, cancel.clone()).await.ok()?;
        let dirty = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&dirty);
        tokio::spawn(async move {
            while changes.next().await.is_some() {
                flag.store(true, Ordering::Release);
            }
        });
        Some(Watch {
            dirty,
            _cancel: cancel.drop_guard(),
        })
    }

    async fn volume_root(&self, volume: &str) -> Option<Location> {
        let volumes =
            crate::settings::platform_mapping::discover_volumes(Arc::clone(&self.platform))
                .await
                .ok()?;
        volumes.into_iter().find_map(|found| {
            let location = Location::from(found.location);
            (found.name == volume || location.uri.ends_with(volume)).then_some(location)
        })
    }

    /// The folder's entries, without hidden ones and without following links.
    async fn list_folder(
        &self,
        folder: &Location,
        subfolders: bool,
    ) -> Result<Vec<EntrySummary>, ApplicationError> {
        if !self.allowed(folder) {
            return Err(ApplicationError::PermissionDenied);
        }
        let provider = self
            .providers
            .resolve(folder)
            .map_err(|_| ApplicationError::NotFound)?;
        let mut entries = Vec::new();
        let mut queue = vec![(folder.clone(), 0_usize)];
        while let Some((location, depth)) = queue.pop() {
            let mut options = ListOptions::default();
            loop {
                let page = provider
                    .list(&location, options.clone(), CancellationToken::new())
                    .await
                    .map_err(|_| ApplicationError::NotFound)?;
                for entry in page.entries {
                    if entry.hidden || entries.len() >= MAX_ENTRIES {
                        continue;
                    }
                    if subfolders && entry.kind == EntryKind::Directory && depth < MAX_DEPTH {
                        queue.push((entry.location.clone(), depth + 1));
                    }
                    entries.push(entry);
                }
                if !page.has_more || page.continuation_token.is_none() {
                    break;
                }
                options.continuation_token = page.continuation_token;
            }
        }
        Ok(entries)
    }

    /// The entries that meet the rule's conditions.
    async fn matching(
        &self,
        rule: &AutomationRuleDto,
        entries: Vec<EntrySummary>,
        now: DateTime<Utc>,
    ) -> Vec<Location> {
        let mut facts: Vec<FileFacts> = entries
            .into_iter()
            .map(|entry| FileFacts {
                folder: entry.kind == EntryKind::Directory,
                location: entry.location,
                name: entry.name,
                size: entry.size,
                modified: entry.modified_at,
                created: entry.created_at,
                tags: Vec::new(),
                camera: None,
            })
            .collect();
        if conditions::needs_tags(&rule.conditions) {
            self.add_tags(&mut facts);
        }
        if conditions::needs_camera(&rule.conditions) {
            self.add_cameras(&mut facts).await;
        }
        facts
            .into_iter()
            .filter(|file| conditions::matches(file, &rule.conditions, now))
            .map(|file| file.location)
            .collect()
    }

    /// Puts each file's tag names on it.
    fn add_tags(&self, facts: &mut [FileFacts]) {
        let names: HashMap<String, String> = self
            .file_tags
            .list_tags()
            .tags
            .into_iter()
            .map(|summary| (summary.tag.id, summary.tag.name))
            .collect();
        for batch in facts.chunks_mut(TAG_BATCH) {
            let request = GetFileTagsRequestDto {
                locations: batch
                    .iter()
                    .map(|file| file.location.clone().into())
                    .collect(),
            };
            let Ok(response) = self.file_tags.get_tags(request) else {
                continue;
            };
            for row in response.tags {
                let location = Location::from(row.location);
                for file in batch.iter_mut().filter(|file| file.location == location) {
                    file.tags = row
                        .tag_ids
                        .iter()
                        .filter_map(|id| names.get(id).cloned())
                        .collect();
                }
            }
        }
    }

    async fn add_cameras(&self, facts: &mut [FileFacts]) {
        for batch in facts.chunks_mut(SUMMARY_BATCH) {
            let request = ReadImageSummariesRequestDto {
                locations: batch
                    .iter()
                    .map(|file| file.location.clone().into())
                    .collect(),
            };
            let Ok(response) =
                crate::agent::image_summary::read_image_summaries(&self.providers, request).await
            else {
                continue;
            };
            for row in response.entries {
                let location = Location::from(row.location);
                for file in batch.iter_mut().filter(|file| file.location == location) {
                    file.camera.clone_from(&row.camera);
                }
            }
        }
    }
}

fn recipe_of(
    recipes: &[RecipeDto],
    rule: &AutomationRuleDto,
) -> Result<RecipeDto, ApplicationError> {
    recipes
        .iter()
        .find(|recipe| recipe.id == rule.recipe_id)
        .cloned()
        .ok_or(ApplicationError::NotFound)
}

fn context(rule: &AutomationRuleDto, files: &[Location]) -> RecipeContextDto {
    let active = match &rule.trigger {
        RuleTriggerDto::Folder { folder, .. } | RuleTriggerDto::Schedule { folder, .. } => {
            Some(folder.clone())
        }
        _ => None,
    };
    RecipeContextDto {
        selection: files.iter().cloned().map(Into::into).collect(),
        active,
        ..Default::default()
    }
}
