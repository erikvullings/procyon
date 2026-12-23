//! One tool the model may call: its definition, what a run produces, and what it may use.
//!
//! A tool is generic over `I`, the host's *interrupt* type: what a tool hands back when the turn
//! must stop for the person (an approval, a draft to review). The harness never looks inside an
//! interrupt; it ends the turn and gives it to the host. Built-in tools that interrupt ask for
//! `I: From<TheirRequest>`, so a host enum with one variant per request works.

use std::any::{Any, TypeId, type_name};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde::de::DeserializeOwned;
use serde_json::Value;
use thiserror::Error;

use crate::change::FileChange;
use crate::edit::EditMatch;
use crate::footprint::{Footprint, Scope, normalize_footprint_path};
use crate::notes::NotesAccess;
use crate::outcome::CallOutcome;
use crate::policy::ToolClass;
use crate::skills::SkillCatalogue;
use crate::store::StoreHandle;
use crate::summarize::{SideModel, WholeText};

/// What a tool shows the person and tells the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    /// A short line for the person ("Read src/main.rs").
    pub step: String,
    /// The result for the model.
    pub text: String,
    /// Files this call changed. Host-only: the loop reports them as
    /// [`TurnEvent::FileChanged`](crate::TurnEvent::FileChanged) and never shows them to the
    /// model, whose view of the change is `text`.
    pub changes: Vec<FileChange>,
    /// How the call ended, for the host (task 0412); the model sees only `text`.
    pub kind: CallOutcome,
    /// How an applied edit matched, for the host.
    pub edit_tier: Option<EditMatch>,
    /// Images for the model to look at (task 0472). A host whose model cannot see images drops
    /// them and keeps `text`, which says what they are.
    pub images: Vec<crate::message::ImagePart>,
}

impl ToolOutput {
    /// An output with its step line and its text for the model.
    pub fn new(step: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            step: step.into(),
            text: text.into(),
            changes: Vec::new(),
            kind: CallOutcome::Ok,
            edit_tier: None,
            images: Vec::new(),
        }
    }

    /// The same output carrying an image, when it is small enough and there is room.
    #[must_use]
    pub fn with_image(mut self, media_type: impl Into<String>, data: Vec<u8>) -> Self {
        if data.len() <= crate::message::MAX_IMAGE_BYTES
            && self.images.len() < crate::message::MAX_RESULT_IMAGES
        {
            self.images.push(crate::message::ImagePart {
                media_type: media_type.into(),
                data,
            });
        }
        self
    }

    /// The same output, classified as `kind`.
    #[must_use]
    pub fn with_kind(mut self, kind: CallOutcome) -> Self {
        self.kind = kind;
        self
    }

    /// The same output, reporting that an edit matched at `tier`.
    #[must_use]
    pub fn with_edit_tier(mut self, tier: EditMatch) -> Self {
        self.edit_tier = Some(tier);
        self
    }

    /// The same output reporting that it changed `change`.
    #[must_use]
    pub fn with_change(mut self, change: FileChange) -> Self {
        self.changes.push(change);
        self
    }

    /// An error for the model, prefixed so it reads as one.
    pub fn error(step: impl Into<String>, message: impl std::fmt::Display) -> Self {
        Self::new(step, format!("Error: {message}")).with_kind(CallOutcome::Failed)
    }

    /// An error for the model that the host can tell from other failures.
    pub fn error_of(
        kind: CallOutcome,
        step: impl Into<String>,
        message: impl std::fmt::Display,
    ) -> Self {
        Self::error(step, message).with_kind(kind)
    }
}

/// What one tool run produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolOutcome<I> {
    /// A result; the turn goes on.
    Output(ToolOutput),
    /// The turn stops for the person; the host decides what happens next.
    Interrupt(I),
}

impl<I> ToolOutcome<I> {
    /// An output with its step line and its text for the model.
    pub fn output(step: impl Into<String>, text: impl Into<String>) -> Self {
        Self::Output(ToolOutput::new(step, text))
    }

    /// An error for the model.
    pub fn error(step: impl Into<String>, message: impl std::fmt::Display) -> Self {
        Self::Output(ToolOutput::error(step, message))
    }

    /// An error for the model that the host can tell from other failures.
    pub fn error_of(
        kind: CallOutcome,
        step: impl Into<String>,
        message: impl std::fmt::Display,
    ) -> Self {
        Self::Output(ToolOutput::error_of(kind, step, message))
    }

    /// The same outcome with its interrupt converted.
    pub fn map_interrupt<J>(self, convert: impl FnOnce(I) -> J) -> ToolOutcome<J> {
        match self {
            Self::Output(output) => ToolOutcome::Output(output),
            Self::Interrupt(interrupt) => ToolOutcome::Interrupt(convert(interrupt)),
        }
    }

    /// The text for the model, for tests of tools that only produce output.
    #[cfg(test)]
    pub(crate) fn expect_text(self) -> String
    where
        I: std::fmt::Debug,
    {
        match self {
            Self::Output(output) => output.text,
            Self::Interrupt(interrupt) => panic!("expected output, got {interrupt:?}"),
        }
    }
}

impl<I> From<ToolOutput> for ToolOutcome<I> {
    fn from(output: ToolOutput) -> Self {
        Self::Output(output)
    }
}

/// Whether a tool may run alongside others in one reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolEffect {
    /// Only looks things up: several such calls of one reply run concurrently.
    ReadOnly,
    /// Changes something or asks the person: runs alone, in order.
    Exclusive,
}

/// Files the tools may look at: a working folder the host sandboxes. The host decides what a path
/// means (local, remote) and what is allowed; every answer is a step line and text for the model.
#[async_trait]
pub trait FileTools: Send + Sync {
    /// Lists a folder, relative to the working folder.
    async fn list_dir(&self, path: &str) -> ToolOutput;
    /// Reads a file's text from byte `offset`.
    async fn read_file(&self, path: &str, offset: usize) -> ToolOutput;
    /// Page `page` (from 1) of a PDF, as a picture or its description. A host that cannot
    /// render pages keeps this refusal.
    async fn read_page(&self, path: &str, _page: u32) -> ToolOutput {
        ToolOutput::error(
            "Read a file",
            format!("{path}: pages cannot be shown as pictures here; read it without `page`."),
        )
    }
    /// Finds lines containing `pattern`.
    async fn grep(&self, pattern: &str, path: Option<&str>) -> ToolOutput;
    /// Finds files whose path matches the glob `pattern` (task 0393). Hosts that cannot keep the
    /// default refusal.
    async fn glob(&self, _pattern: &str, _path: Option<&str>) -> ToolOutput {
        ToolOutput::error(
            "Found files",
            "glob is not available here; use list_dir or grep.",
        )
    }
    /// `path` as the sandbox reads it, for the footprint of a call (task 0367): relative to the
    /// working folder, inside it, symlinks resolved. `Err` holds the message for the model. The
    /// default checks the path without touching the disk; hosts that can resolve symlinks
    /// override it.
    async fn footprint_path(&self, path: &str) -> Result<String, String> {
        normalize_footprint_path(path)
    }
    /// The whole text of a file (a document converted), up to about `max` bytes, for a tool that
    /// hands it to a model call of its own instead of the conversation. `Err` holds the message
    /// for the model. Hosts that cannot do this keep the default.
    async fn read_whole(&self, _path: &str, _max: usize) -> Result<WholeText, String> {
        Err("reading whole files is not available here.".to_owned())
    }
}

/// Why a document inside a skill folder could not be read as text.
#[derive(Debug, Clone, Error, PartialEq, Eq)]
#[error("{0}")]
pub struct DocumentError(pub String);

/// Reads a document (PDF, Word, ...) inside a skill's folder as text, when the host has a
/// converter. The harness has already checked `path` against the skill's sandbox: it is a regular
/// file inside the skill folder, not secret-looking, reached without leaving the folder.
#[async_trait]
pub trait SkillDocuments: Send + Sync {
    /// The text of the file at `path` (already checked against the skill's sandbox, in `store`'s
    /// path form) from byte `offset`, or `None` when it is not a document this host converts (the
    /// harness then reads it as plain text).
    async fn read(
        &self,
        store: &StoreHandle,
        path: &str,
        offset: usize,
    ) -> Option<Result<String, DocumentError>>;
}

/// Capabilities a host adds without the harness knowing them (task 0384): one value per type,
/// read back with [`ToolContext::get`]. This is where every new capability goes (LSP, git,
/// semantic search); [`ToolContext`] keeps typed slots only for what the loop or the permission
/// policy must read before a call (ADR 0013). When only one tool pack needs a capability, it can
/// go straight into the pack's constructor (`Arc<dyn …>`, since registries are built per
/// request).
#[derive(Clone, Default)]
pub struct Extensions {
    values: HashMap<TypeId, Arc<dyn Any + Send + Sync>>,
}

impl Extensions {
    /// An empty map.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `value`, replacing one of the same type. Use a handle type of your own (`Arc<dyn
    /// Lsp>` inside a newtype) so two capabilities of the same shape do not collide.
    #[must_use]
    pub fn with<T: Send + Sync + 'static>(mut self, value: T) -> Self {
        self.values.insert(TypeId::of::<T>(), Arc::new(value));
        self
    }

    /// The value of type `T`, when one was added.
    pub fn get<T: 'static>(&self) -> Option<&T> {
        self.values
            .get(&TypeId::of::<T>())
            .and_then(|value| value.downcast_ref())
    }
}

/// A capability the host did not provide; the model hears which one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("{capability} is not available here.")]
pub struct MissingCapability {
    /// The type's name, as `std::any::type_name` gives it.
    pub capability: &'static str,
}

impl MissingCapability {
    /// The error outcome a tool returns to the model.
    pub fn outcome<I>(self) -> ToolOutcome<I> {
        ToolOutcome::error("Not available", self.to_string())
    }
}

/// What tools may use during one request. Every capability is optional: a tool whose capability
/// is missing tells the model so.
///
/// **Do not add a slot for a new capability.** Put it in [`Extensions`]. A typed slot is only for
/// what [`run_turn`](crate::run_turn) or the permission policy must read before a call (a gate,
/// or a channel the loop sets for each call); see `docs/decisions/0013-tool-capability-
/// injection.md`. The slots below are a closed set, which a test enforces.
#[derive(Clone, Copy)]
pub struct ToolContext<'a> {
    /// The skills of this request.
    pub skills: &'a SkillCatalogue,
    /// The notes folder, when set up.
    pub notes: Option<&'a dyn NotesAccess>,
    /// The sandboxed working folder, when there is one.
    pub files: Option<&'a dyn FileTools>,
    /// The document converter for files inside skill folders, when the host has one.
    pub documents: Option<&'a dyn SkillDocuments>,
    /// Model calls outside the conversation (`summarize_file`), when the host has them.
    pub side_model: Option<&'a dyn SideModel>,
    /// Changing files (`edit_file`, `write_file`, task 0371), when the host allows it.
    pub changes: Option<&'a dyn crate::file_changes::FileChanges>,
    /// Asks the person before a source tool runs (task 0370); without it such tools do not run.
    pub source_gate: Option<&'a dyn crate::source::SourceGate>,
    /// Reading web pages (`web_fetch`, task 0363), when the host allows it.
    pub web: Option<&'a dyn crate::web::WebAccess>,
    /// Searching the web (`web_search`, task 0472), when the host has a provider set up.
    pub web_search: Option<&'a dyn crate::web::WebSearch>,
    /// Running commands in the working folder (`exec`, task 0392), when the host allows it.
    pub commands: Option<&'a dyn crate::exec::CommandRunner>,
    /// Where a long-running tool reports what it is doing, as one short line such as
    /// `Summarising a.pdf: part 2 of 5`. [`run_turn`](crate::run_turn) sets it for each call and
    /// shows the person the latest report until the call's step line replaces it. Report through
    /// [`report`](Self::report).
    pub progress: Option<&'a (dyn Fn(String) + Send + Sync)>,
    /// Where a tool that waits for the person announces what it waits for. [`run_turn`] sets it for
    /// each call; announce through [`announce`](Self::announce).
    ///
    /// [`run_turn`]: crate::run_turn
    pub approvals: Option<&'a (dyn Fn(crate::FileApproval) + Send + Sync)>,
    /// Asks the person whether a call the policy wants approved may run, for tools that do not ask
    /// by themselves (task 0391). Without it such calls do not run.
    pub permission_gate: Option<&'a dyn crate::policy::PermissionGate>,
    /// Nested turns for the `task` tool (task 0395), when the host offers them.
    pub sub_agents: Option<&'a dyn crate::subagent::SubAgents>,
    /// The todo list and approved plan of the conversation (task 0396), when the host keeps one.
    pub plan: Option<&'a crate::plan::PlanBoard>,
    /// Whether the permission policy already approved this call (task 0391): a tool that would ask
    /// the person (a file change, a tool from outside the app) skips the question. Set by
    /// [`run_turn`](crate::run_turn) for each call.
    pub approved: bool,
    /// The permission policy of the turn, set by [`run_turn`](crate::run_turn) for each call, for a
    /// tool that runs other tools itself (`run_code`, task 0469) and must judge each of them the
    /// way the loop would.
    pub policy: Option<&'a crate::policy::Policy>,
    /// The filter [`run_turn`](crate::run_turn) applies to every result before the model sees it
    /// (secret redaction), for a tool that runs other tools itself and must not hand their raw
    /// output to code the model wrote.
    pub result_filter: Option<&'a crate::turn::ResultFilter>,
    /// Capabilities the host added beyond the slots above (task 0384); read with
    /// [`get`](Self::get) or [`require`](Self::require).
    pub extensions: Option<&'a Extensions>,
}

impl<'a> ToolContext<'a> {
    /// A context with only a skills catalogue.
    pub fn new(skills: &'a SkillCatalogue) -> Self {
        Self {
            skills,
            notes: None,
            files: None,
            documents: None,
            side_model: None,
            changes: None,
            source_gate: None,
            web: None,
            web_search: None,
            commands: None,
            progress: None,
            approvals: None,
            permission_gate: None,
            sub_agents: None,
            plan: None,
            approved: false,
            policy: None,
            result_filter: None,
            extensions: None,
        }
    }

    /// The host-added capability of type `T`, when there is one.
    pub fn get<T: 'static>(&self) -> Option<&'a T> {
        self.extensions?.get::<T>()
    }

    /// The host-added capability of type `T`.
    ///
    /// # Errors
    ///
    /// [`MissingCapability`], which a tool turns into a clear error for the model with
    /// [`outcome`](MissingCapability::outcome).
    pub fn require<T: 'static>(&self) -> Result<&'a T, MissingCapability> {
        self.get::<T>().ok_or(MissingCapability {
            capability: type_name::<T>(),
        })
    }

    /// Shows the person a change they must approve; nothing happens when no one listens.
    pub fn announce(&self, approval: crate::FileApproval) {
        if let Some(approvals) = self.approvals {
            approvals(approval);
        }
    }

    /// Reports what this call is doing now; nothing happens when no one listens.
    pub fn report(&self, text: impl Into<String>) {
        if let Some(progress) = self.progress {
            progress(text.into());
        }
    }
}

/// An argument object could not be normalized or decoded.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum ArgumentError {
    /// The model sent a scalar or array in place of an object.
    #[error("expected a JSON object")]
    ExpectedObject,
    /// Two spellings resolved to the same declared field.
    #[error("argument {0} was supplied more than once (including aliases)")]
    Duplicate(String),
    /// Unknown and missing fields, with spelling suggestions.
    #[error("{0}")]
    FieldNames(String),
    /// The value did not fit the tool's argument type.
    #[error(transparent)]
    Decode(#[from] serde_json::Error),
}

/// One tool the model may call, with raw JSON arguments. Most tools implement [`TypedTool`]
/// instead and are registered wrapped in [`Typed`].
#[async_trait]
pub trait AgentTool<I>: Send + Sync {
    /// The tool's name, as the model calls it. Static tools return a borrowed literal; tools
    /// discovered at run time (MCP) return an owned string.
    fn name(&self) -> Cow<'static, str>;
    /// One or two sentences for the model.
    fn description(&self) -> Cow<'static, str>;
    /// JSON Schema of the arguments: an object with `properties` and `required`.
    fn input_schema(&self) -> Value;
    /// Whether the tool may run alongside other read-only calls.
    fn effect(&self) -> ToolEffect {
        ToolEffect::Exclusive
    }
    /// What a call with these (raw) arguments reads and changes, so calls on different files can
    /// run together (task 0367). Paths are checked by the loop before any conflict check. The
    /// default follows [`effect`](Self::effect): read-only tools read anything and change
    /// nothing, all others may touch anything and run alone.
    fn footprint(&self, _args: &Value) -> Footprint {
        Footprint::for_effect(self.effect())
    }
    /// What kind of thing the tool does, which the permission mode's default is chosen by (task
    /// 0391). The default follows [`effect`](Self::effect).
    fn class(&self) -> ToolClass {
        ToolClass::for_effect(self.effect())
    }
    /// Whether the tool asks the person by itself when a call needs approval (file changes,
    /// commands, tools from outside the app). When it does not, the loop asks through the host's
    /// [`PermissionGate`](crate::PermissionGate).
    fn asks_person(&self) -> bool {
        false
    }
    /// Whether a read-only call may start while the reply is still being written (task 0468).
    /// A reply that is asked again runs its calls again, so a tool with effects the policy does
    /// not see says no.
    fn starts_early(&self) -> bool {
        true
    }
    /// What permission rules match a call against: its command line, its URL. The default is the
    /// paths of the call's [`footprint`](Self::footprint).
    fn subjects(&self, args: &Value) -> Vec<String> {
        footprint_paths(&self.footprint(args))
    }
    /// Canonical arguments used for validation and repeat detection.
    fn normalize_arguments(&self, args: Value) -> Result<Value, ArgumentError> {
        Ok(args)
    }
    /// Runs the tool with its raw arguments.
    async fn run(&self, ctx: &ToolContext<'_>, args: Value) -> ToolOutcome<I>;
}

/// A tool with typed arguments. The schema is derived from `Args` (doc comments become the
/// descriptions the model sees), and arguments that do not fit never reach [`run_typed`]: the
/// model gets a uniform error naming the expected arguments instead.
///
/// [`run_typed`]: TypedTool::run_typed
#[async_trait]
pub trait TypedTool<I>: Send + Sync {
    /// The arguments.
    type Args: DeserializeOwned + JsonSchema + Send;
    /// The tool's name, as the model calls it.
    fn name(&self) -> &'static str;
    /// One or two sentences for the model.
    fn description(&self) -> &'static str;
    /// Whether the tool may run alongside other read-only calls.
    fn effect(&self) -> ToolEffect {
        ToolEffect::Exclusive
    }
    /// What a call reads and changes (see [`AgentTool::footprint`]); the default follows
    /// [`effect`](Self::effect).
    fn footprint(&self, _args: &Self::Args) -> Footprint {
        Footprint::for_effect(self.effect())
    }
    /// JSON Schema of the arguments; derived from `Args` unless overridden.
    fn input_schema(&self) -> Value {
        schema_for::<Self::Args>()
    }
    /// Accepted alternative spellings grouped by schema property.
    fn argument_aliases(&self) -> &'static [(&'static str, &'static [&'static str])] {
        &[]
    }
    /// What kind of thing the tool does (see [`AgentTool::class`]).
    fn class(&self) -> ToolClass {
        ToolClass::for_effect(self.effect())
    }
    /// Whether the tool asks the person by itself (see [`AgentTool::asks_person`]).
    fn asks_person(&self) -> bool {
        false
    }
    /// Whether a read-only call may start early (see [`AgentTool::starts_early`]).
    fn starts_early(&self) -> bool {
        true
    }
    /// The one subject permission rules match a call against (its command line, its URL); `None`
    /// uses the paths of the call's footprint.
    fn subject(&self, _args: &Self::Args) -> Option<String> {
        None
    }
    /// Runs the tool with checked arguments.
    async fn run_typed(&self, ctx: &ToolContext<'_>, args: Self::Args) -> ToolOutcome<I>;
}

/// Registers a [`TypedTool`] as an [`AgentTool`].
pub struct Typed<T>(pub T);

#[async_trait]
impl<I, T> AgentTool<I> for Typed<T>
where
    T: TypedTool<I>,
    I: Send + 'static,
{
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed(self.0.name())
    }

    fn description(&self) -> Cow<'static, str> {
        Cow::Borrowed(self.0.description())
    }

    fn input_schema(&self) -> Value {
        self.0.input_schema()
    }

    fn effect(&self) -> ToolEffect {
        self.0.effect()
    }

    fn footprint(&self, args: &Value) -> Footprint {
        match self.decode(args) {
            Ok(args) => self.0.footprint(&args),
            // Arguments that do not decode never run the tool; the safe footprint costs nothing.
            Err(_) => Footprint::anything(),
        }
    }

    fn class(&self) -> ToolClass {
        self.0.class()
    }

    fn asks_person(&self) -> bool {
        self.0.asks_person()
    }

    fn starts_early(&self) -> bool {
        self.0.starts_early()
    }

    fn subjects(&self, args: &Value) -> Vec<String> {
        match self.decode(args) {
            Ok(args) => match self.0.subject(&args) {
                Some(subject) => vec![subject],
                None => footprint_paths(&self.0.footprint(&args)),
            },
            Err(_) => Vec::new(),
        }
    }

    fn normalize_arguments(&self, args: Value) -> Result<Value, ArgumentError> {
        let schema = self.0.input_schema();
        let args = if args.is_null() {
            serde_json::json!({})
        } else {
            args
        };
        let Some(args) = args.as_object() else {
            return Err(ArgumentError::ExpectedObject);
        };
        let mut normalized = serde_json::Map::new();
        for (key, value) in args {
            let canonical = schema["properties"]
                .as_object()
                .and_then(|properties| {
                    properties
                        .keys()
                        .find(|name| same_argument(name, key))
                        .map(String::as_str)
                })
                .or_else(|| {
                    self.0
                        .argument_aliases()
                        .iter()
                        .find_map(|(name, aliases)| {
                            aliases
                                .iter()
                                .any(|alias| same_argument(alias, key))
                                .then_some(*name)
                        })
                })
                .unwrap_or(key);
            if normalized
                .insert(canonical.to_owned(), value.clone())
                .is_some()
            {
                return Err(ArgumentError::Duplicate(canonical.to_owned()));
            }
        }
        Ok(Value::Object(normalized))
    }

    async fn run(&self, ctx: &ToolContext<'_>, args: Value) -> ToolOutcome<I> {
        let decoded = self.normalize_arguments(args).and_then(|mut args| {
            let schema = self.0.input_schema();
            crate::registry::check_argument_names(&schema, &args)
                .map_err(ArgumentError::FieldNames)?;
            // The arguments as the tool will get them: aliases are resolved, so a value that
            // breaks the schema is refused before it reaches the tool.
            crate::schema_check::validate(&schema, &args).map_err(ArgumentError::FieldNames)?;
            crate::schema_check::whole_floats_to_integers(&schema, &mut args);
            serde_json::from_value::<T::Args>(args).map_err(ArgumentError::from)
        });
        match decoded {
            Ok(args) => self.0.run_typed(ctx, args).await,
            Err(error) => ToolOutcome::error_of(
                CallOutcome::InvalidArguments,
                format!("Could not call {}", self.0.name()),
                format!(
                    "invalid arguments for {}: {error}. Arguments: {}",
                    self.0.name(),
                    crate::registry::arguments_hint(&self.0.input_schema())
                ),
            ),
        }
    }
}

impl<T> Typed<T> {
    /// The arguments as the tool would get them, for footprints and subjects.
    fn decode<I>(&self, args: &Value) -> Result<T::Args, ArgumentError>
    where
        T: TypedTool<I>,
        I: Send + 'static,
    {
        AgentTool::<I>::normalize_arguments(self, args.clone())
            .and_then(|args| serde_json::from_value::<T::Args>(args).map_err(ArgumentError::from))
    }
}

/// The paths a footprint names, what it changes first.
fn footprint_paths(footprint: &Footprint) -> Vec<String> {
    let mut paths = Vec::new();
    for scope in [&footprint.writes, &footprint.reads] {
        if let Scope::Paths(names) = scope {
            for name in names {
                if !paths.contains(name) {
                    paths.push(name.clone());
                }
            }
        }
    }
    paths
}

fn same_argument(left: &str, right: &str) -> bool {
    left == right || snake_case(left) == snake_case(right)
}

fn snake_case(name: &str) -> String {
    let mut snake = String::with_capacity(name.len());
    for character in name.chars() {
        if character.is_ascii_uppercase() {
            snake.push('_');
            snake.push(character.to_ascii_lowercase());
        } else {
            snake.push(character);
        }
    }
    snake
}

/// The JSON Schema of `T` as tool-calling endpoints accept it: one inline object schema, without
/// the meta keys, `"type": ["x", "null"]` collapsed to `"x"` (optional is what `required` says)
/// and without schemars' integer formats (`uint`), which strict validators reject.
pub fn schema_for<T: JsonSchema>() -> Value {
    let generator = SchemaSettings::draft2020_12()
        .with(|settings| settings.inline_subschemas = true)
        .into_generator();
    let mut schema: Value = generator.into_root_schema_for::<T>().into();
    if let Some(object) = schema.as_object_mut() {
        object.remove("$schema");
        object.remove("title");
    }
    normalize(&mut schema);
    schema
}

fn normalize(schema: &mut Value) {
    match schema {
        Value::Object(object) => {
            if let Some(Value::Array(kinds)) = object.get("type") {
                let concrete: Vec<Value> = kinds
                    .iter()
                    .filter(|kind| kind.as_str() != Some("null"))
                    .cloned()
                    .collect();
                if concrete.len() == 1 {
                    object.insert("type".to_owned(), concrete[0].clone());
                }
            }
            if object
                .get("format")
                .and_then(Value::as_str)
                .is_some_and(|format| format.starts_with("uint") || format.starts_with("int"))
            {
                object.remove("format");
            }
            for value in object.values_mut() {
                normalize(value);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(normalize),
        _ => {}
    }
}

#[cfg(test)]
mod extension_tests {
    use super::*;
    use crate::skills::SkillCatalogue;

    struct Lsp(u8);
    struct Git;

    #[test]
    fn a_capability_is_found_by_type_and_a_missing_one_is_named() {
        let skills = SkillCatalogue::default();
        let extensions = Extensions::new().with(Lsp(7));
        let mut ctx = ToolContext::new(&skills);
        assert!(ctx.get::<Lsp>().is_none());
        ctx.extensions = Some(&extensions);
        assert_eq!(ctx.require::<Lsp>().unwrap().0, 7);
        let missing = ctx.require::<Git>().err().unwrap();
        assert!(missing.to_string().contains("Git"));
        assert!(missing.to_string().ends_with("is not available here."));
        let outcome: ToolOutcome<()> = missing.outcome();
        assert!(format!("{outcome:?}").contains("not available"));
    }
}

#[cfg(test)]
mod slot_tests {
    /// The slots of `ToolContext`, by kind (ADR 0013). A new capability is an `Extensions` value,
    /// not a slot: add to this list only when the loop or the policy must read it before a call.
    const SLOTS: &[&str] = &[
        // Loop-owned: set by `run_turn` for each call.
        "progress",
        "approvals",
        "approved",
        "policy",
        "result_filter",
        // Gates the policy decides on.
        "permission_gate",
        "source_gate",
        "changes",
        "web",
        "web_search",
        "commands",
        // Core capabilities the harness ships tools for.
        "skills",
        "notes",
        "files",
        "documents",
        "side_model",
        // Grandfathered; they move to `Extensions` when something else touches them.
        "sub_agents",
        "plan",
        // The escape hatch.
        "extensions",
    ];

    fn declared_slots() -> Vec<String> {
        let source = include_str!("tool.rs");
        let start = source.find("pub struct ToolContext<'a> {").unwrap();
        let body = &source[start..];
        let body = &body[..body.find("\n}\n").unwrap()];
        body.lines()
            .map(str::trim)
            .filter(|line| !line.starts_with("//"))
            .skip(1)
            .filter_map(|line| line.strip_prefix("pub "))
            .filter_map(|line| line.split(':').next())
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn tool_context_slots_are_a_closed_set() {
        let mut declared = declared_slots();
        declared.sort();
        let mut expected: Vec<String> = SLOTS.iter().map(|slot| (*slot).to_owned()).collect();
        expected.sort();
        assert_eq!(
            declared, expected,
            "ToolContext slots changed. A new capability belongs in `Extensions`, not in a slot; \
             see docs/decisions/0013-tool-capability-injection.md before editing this list."
        );
    }
}
