//! The tools one agent offers, and what the model is told about them: either a generated prompt
//! section (text protocol) or a list of specs for an endpoint that calls tools natively.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde_json::{Value, json};

use crate::dialect::Dialect;
use crate::protocol::{RawCall, parse_calls};
use crate::skills::SkillCatalogue;
use crate::tool::AgentTool;

/// How the model calls tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolCalling {
    /// The endpoint takes the tools as a list and returns structured calls.
    Native,
    /// The prompt describes the tools and the model writes `TOOL {json}` lines.
    Text,
}

/// One tool as an endpoint's `tools` list needs it.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    /// The tool's name.
    pub name: Cow<'static, str>,
    /// What it does.
    pub description: Cow<'static, str>,
    /// JSON Schema of its arguments.
    pub schema: Value,
}

struct Entry<I> {
    tool: Arc<dyn AgentTool<I>>,
    /// Built once at registration: the schema is needed for every prompt and request.
    spec: ToolSpec,
}

impl<I> Clone for Entry<I> {
    fn clone(&self) -> Self {
        Self {
            tool: Arc::clone(&self.tool),
            spec: self.spec.clone(),
        }
    }
}

/// The tools one agent offers, by name.
pub struct ToolRegistry<I> {
    tools: BTreeMap<Cow<'static, str>, Entry<I>>,
    /// Tools the model is not told about; a call to one is still understood and run.
    hidden: BTreeSet<Cow<'static, str>>,
    /// The names the model is told (task 0423); the tools stay registered under their own.
    dialect: Dialect,
}

impl<I> Default for ToolRegistry<I> {
    fn default() -> Self {
        Self {
            tools: BTreeMap::new(),
            hidden: BTreeSet::new(),
            dialect: Dialect::canonical(),
        }
    }
}

impl<I> Clone for ToolRegistry<I> {
    fn clone(&self) -> Self {
        Self {
            tools: self.tools.clone(),
            hidden: self.hidden.clone(),
            dialect: self.dialect.clone(),
        }
    }
}

/// A call the model wrote to a registered tool.
pub struct ParsedCall<I> {
    /// The endpoint's id for a native call, when it sent one.
    pub id: Option<String>,
    /// The name supplied by the model.
    pub name: String,
    /// The tool that was named.
    pub tool: Arc<dyn AgentTool<I>>,
    /// Its arguments as the model wrote them.
    pub args: Value,
    /// Whether the arguments were not valid JSON and the parser repaired them (task 0408).
    pub repaired_json: bool,
}

/// The instruction for the text protocol, ahead of the tool list.
const TEXT_PROTOCOL: &str = "To use a tool, write a line `TOOL {json}` (one line per call) and \
     nothing after it, then wait for the result.";

impl<I> ToolRegistry<I> {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a tool, replacing one of the same name.
    pub fn register(&mut self, tool: impl AgentTool<I> + 'static) -> &mut Self {
        let spec = ToolSpec {
            name: tool.name(),
            description: tool.description(),
            schema: sorted_keys(tool.input_schema()),
        };
        self.tools.insert(
            spec.name.clone(),
            Entry {
                tool: Arc::new(tool),
                spec,
            },
        );
        self
    }

    /// Presents the tools under the names of `dialect` (task 0423). Calls in those names and in
    /// the canonical ones both reach the tool, and everything after parsing sees canonical names.
    /// A presented name that a registered tool already has is not used: that tool keeps it.
    pub fn set_dialect(&mut self, mut dialect: Dialect) -> &mut Self {
        dialect.tools.retain(|canonical, tool| {
            tool.name == *canonical || !self.tools.contains_key(tool.name.as_str())
        });
        self.dialect = dialect;
        self
    }

    /// The dialect the tools are presented in.
    pub fn dialect(&self) -> &Dialect {
        &self.dialect
    }

    /// A call written in the dialect's names, under the canonical ones.
    pub(crate) fn canonical_call(&self, name: &str, arguments: Value) -> (String, Value) {
        match self.dialect.canonical_name(name) {
            Some(canonical) if !self.tools.contains_key(name) => (
                canonical.to_owned(),
                self.dialect.canonical_arguments(canonical, arguments),
            ),
            _ => (name.to_owned(), arguments),
        }
    }

    /// The same tools, each replaced by what `wrap` makes of it; what the model is told stays.
    pub(crate) fn wrap_tools(
        &self,
        mut wrap: impl FnMut(Arc<dyn AgentTool<I>>) -> Arc<dyn AgentTool<I>>,
    ) -> Self {
        let mut wrapped = self.clone();
        for entry in wrapped.tools.values_mut() {
            entry.tool = wrap(Arc::clone(&entry.tool));
        }
        wrapped
    }

    /// Replaces what the model is told a tool does, for a host that knows more (say, which
    /// document formats its file reader converts); `false` when no such tool is registered.
    pub fn describe(&mut self, name: &str, description: impl Into<Cow<'static, str>>) -> bool {
        match self.tools.get_mut(name) {
            Some(entry) => {
                entry.spec.description = description.into();
                true
            }
            None => false,
        }
    }

    /// Stops telling the model about a tool, or starts again. A hidden tool stays registered, so a
    /// call to it is still understood and answered by the tool (for example "changing files is
    /// turned off") rather than reported as unknown. `false` when no such tool is registered.
    pub fn set_hidden(&mut self, name: &str, hidden: bool) -> bool {
        let Some(registered) = self.tools.get_key_value(name).map(|(key, _)| key.clone()) else {
            return false;
        };
        if hidden {
            self.hidden.insert(registered);
        } else {
            self.hidden.remove(name);
        }
        true
    }

    /// The tools the model is told about.
    fn visible(&self) -> impl Iterator<Item = &Entry<I>> {
        self.tools
            .iter()
            .filter(|(name, _)| !self.hidden.contains(name.as_ref()))
            .map(|(_, entry)| entry)
    }

    /// Removes a tool; `true` when there was one.
    pub fn remove(&mut self, name: &str) -> bool {
        self.tools.remove(name).is_some()
    }

    /// The tool registered under `name`, hidden or not.
    #[must_use]
    pub fn tool(&self, name: &str) -> Option<Arc<dyn AgentTool<I>>> {
        self.tools.get(name).map(|entry| Arc::clone(&entry.tool))
    }

    /// Whether a tool of that name is registered.
    pub fn contains(&self, name: &str) -> bool {
        self.tools.contains_key(name)
    }

    /// The registered tool names, sorted.
    pub fn names(&self) -> impl Iterator<Item = &str> + '_ {
        self.tools.keys().map(AsRef::as_ref)
    }

    /// The names of the tools the model is told about, sorted: the registered ones that are not
    /// hidden.
    pub fn offered(&self) -> impl Iterator<Item = &str> + '_ {
        self.visible().map(|entry| entry.spec.name.as_ref())
    }

    /// Whether no tool is registered.
    pub fn is_empty(&self) -> bool {
        self.tools.is_empty()
    }

    /// The calls of a model reply, in order, at most `max` (see the protocol module for the forms
    /// that count).
    pub fn parse(&self, reply: &str, max: usize) -> Vec<ParsedCall<I>> {
        self.parse_calls(reply, max, false)
    }

    pub(crate) fn parse_turn(&self, reply: &str, max: usize) -> Vec<ParsedCall<I>> {
        self.parse_calls(reply, max, true)
    }

    /// The calls a native endpoint made (task 0463), in order, at most `max`. Their names are not
    /// filtered: an unknown tool is answered, like a call in the text protocol.
    pub(crate) fn parse_native(
        &self,
        calls: &[crate::NativeCall],
        max: usize,
    ) -> Vec<ParsedCall<I>> {
        calls
            .iter()
            .take(max)
            .filter_map(|call| self.resolve(crate::protocol::native_raw_call(call), true))
            .collect()
    }

    /// The registered tool `name` means, as itself or as the dialect presents it.
    fn registered(&self, name: &str) -> Option<&str> {
        self.tools
            .get_key_value(name)
            .or_else(|| {
                let canonical = self.dialect.canonical_name(name)?;
                self.tools.get_key_value(canonical)
            })
            .map(|(name, _)| name.as_ref())
    }

    fn parse_calls(&self, reply: &str, max: usize, report_unknown: bool) -> Vec<ParsedCall<I>> {
        let known = |name: &str| self.registered(name).is_some();
        parse_calls(reply, &known, max, report_unknown)
            .into_iter()
            .filter_map(|raw| self.resolve(raw, report_unknown))
            .collect()
    }

    fn resolve(&self, raw: RawCall, report_unknown: bool) -> Option<ParsedCall<I>> {
        let RawCall {
            id,
            name,
            args,
            repaired_json,
        } = raw;
        // A model may write a namespace before the name (`todo.todo`, `functions.read_file`); the
        // tool is the last segment when that names a registered tool. An exact name wins.
        let unprefixed = name
            .rsplit_once('.')
            .map(|(_, last)| last.to_owned())
            .filter(|last| self.registered(&name).is_none() && self.registered(last).is_some());
        let name = unprefixed.unwrap_or(name);
        let (name, args) = match self.registered(&name) {
            Some(canonical) => (
                canonical.to_owned(),
                self.dialect.canonical_arguments(canonical, args),
            ),
            None => (name, args),
        };
        let tool = if let Some(entry) = self.tools.get(name.as_str()) {
            Arc::clone(&entry.tool)
        } else if report_unknown {
            let presented = self.names().map(|name| self.dialect.presented_name(name));
            let suggestion = closest_name(&name, presented)
                .map_or_else(String::new, |closest| format!(" Did you mean {closest:?}?"));
            Arc::new(UnknownTool(format!("unknown tool {name:?}.{suggestion}")))
        } else {
            return None;
        };
        Some(ParsedCall {
            id,
            name,
            tool,
            args,
            repaired_json,
        })
    }

    /// The visible tools as specs, for an endpoint that calls tools natively.
    pub fn specs(&self) -> Vec<ToolSpec> {
        self.visible().map(|entry| self.presented(entry)).collect()
    }

    /// A tool's spec as the dialect presents it.
    fn presented(&self, entry: &Entry<I>) -> ToolSpec {
        let spec = &entry.spec;
        let dialect = &self.dialect;
        ToolSpec {
            name: match dialect.tools.get(spec.name.as_ref()) {
                Some(tool) => Cow::Owned(tool.name.clone()),
                None => spec.name.clone(),
            },
            description: match dialect.description(&spec.name) {
                Some(description) => Cow::Owned(description.to_owned()),
                None => spec.description.clone(),
            },
            schema: sorted_keys(dialect.presented_schema(&spec.name, &spec.schema)),
        }
    }

    /// The prompt section that teaches the text protocol and describes every tool, generated from
    /// the registered definitions. Empty without tools.
    pub fn prompt_section(&self) -> String {
        if self.visible().next().is_none() {
            return String::new();
        }
        let mut text = format!("{TEXT_PROTOCOL}\nTools:");
        for spec in self.specs() {
            let ToolSpec {
                name,
                description,
                schema,
            } = &spec;
            text.push_str(&format!(
                "\n- {name}: {description} Arguments: {}. Example: TOOL {}",
                arguments_hint(schema),
                example_call(name, schema)
            ));
        }
        text
    }

    /// The tool part of a system prompt for `calling`: the text protocol and the tools for
    /// [`ToolCalling::Text`]; nothing for [`ToolCalling::Native`], where the endpoint gets
    /// [`specs`](Self::specs) instead.
    pub fn prompt_for(&self, calling: ToolCalling) -> String {
        match calling {
            ToolCalling::Native => String::new(),
            ToolCalling::Text => self.prompt_section(),
        }
    }

    /// The specs to send for `calling`: all of them natively, none for the text protocol.
    pub fn specs_for(&self, calling: ToolCalling) -> Vec<ToolSpec> {
        match calling {
            ToolCalling::Native => self.specs(),
            ToolCalling::Text => Vec::new(),
        }
    }
}

/// A system prompt from its parts: the host's base text, the tool section for `calling`, and the
/// skills catalogue. Empty sections are left out. Nothing here depends on the request, so the
/// prompt is the same for every request of a session and a model server can reuse what it has
/// read of it (task 0465); what depends on the request goes after the history.
pub fn compose_system_prompt<I>(
    base: &str,
    registry: &ToolRegistry<I>,
    calling: ToolCalling,
    skills: &SkillCatalogue,
) -> String {
    let mut prompt = base.trim_end().to_owned();
    for section in [registry.prompt_for(calling), skills.catalog_section()] {
        if !section.is_empty() {
            prompt.push_str("\n\n");
            prompt.push_str(&section);
        }
    }
    prompt
}

/// `value` with the keys of every object in sorted order. Whether a JSON object keeps its keys
/// sorted or in insertion order depends on the features of the whole build, and a tool's schema
/// is part of the prompt: a different order is a different prefix (task 0465).
pub(crate) fn sorted_keys(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map.into_iter().collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(
                entries
                    .into_iter()
                    .map(|(key, value)| (key, sorted_keys(value)))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(items.into_iter().map(sorted_keys).collect()),
        other => other,
    }
}

fn type_of(property: &Value) -> &str {
    match property.get("type") {
        Some(Value::String(kind)) => kind,
        Some(Value::Array(kinds)) => kinds
            .iter()
            .filter_map(Value::as_str)
            .find(|kind| *kind != "null")
            .unwrap_or("string"),
        _ => "string",
    }
}

fn required_of(schema: &Value) -> Vec<&str> {
    schema
        .get("required")
        .and_then(Value::as_array)
        .map(|names| names.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

/// Picks the closest declared spelling by edit distance, preferring alphabetical ties.
fn closest_name<'a>(input: &str, names: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let input: Vec<_> = input.chars().take(128).collect();
    names.min_by_key(|name| {
        let mut row: Vec<_> = (0..=input.len()).collect();
        for (index, character) in name.chars().enumerate() {
            let mut diagonal = row[0];
            row[0] = index + 1;
            for (column, input) in input.iter().enumerate() {
                let previous = row[column + 1];
                row[column + 1] = (diagonal + usize::from(character != *input))
                    .min(1 + previous.min(row[column]));
                diagonal = previous;
            }
        }
        (row[input.len()], *name)
    })
}

pub(crate) fn check_argument_names(schema: &Value, args: &Value) -> Result<(), String> {
    let Some(args) = args.as_object() else {
        return Ok(());
    };
    let properties = schema["properties"].as_object();
    let missing: Vec<_> = required_of(schema)
        .into_iter()
        .filter(|key| !args.contains_key(*key))
        .collect();
    let mut errors = Vec::new();
    for key in args.keys() {
        if properties.is_some_and(|properties| properties.contains_key(key)) {
            continue;
        }
        let suggestion = closest_name(
            key,
            properties
                .into_iter()
                .flat_map(|map| map.keys().map(String::as_str)),
        );
        errors.push(match suggestion {
            Some(name) => format!("unknown field {key:?}; did you mean {name:?}?"),
            None => format!("unknown field {key:?}"),
        });
    }
    if !missing.is_empty() {
        errors.push(format!("missing required fields: {}", missing.join(", ")));
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join(" "))
    }
}

/// `path (string), offset (integer, optional)` from a schema.
pub(crate) fn arguments_hint(schema: &Value) -> String {
    let required = required_of(schema);
    let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
        return "none".to_owned();
    };
    if properties.is_empty() {
        return "none".to_owned();
    }
    properties
        .iter()
        .map(|(name, property)| {
            let optional = if required.contains(&name.as_str()) {
                ""
            } else {
                ", optional"
            };
            format!("{name} ({}{optional})", type_of(property))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// A compact call from a schema: the required arguments with placeholder values.
fn example_call(name: &str, schema: &Value) -> String {
    let mut call = json!({ "tool": name });
    let required = required_of(schema);
    if let (Some(properties), Some(object)) = (
        schema.get("properties").and_then(Value::as_object),
        call.as_object_mut(),
    ) {
        for (key, property) in properties {
            if !required.contains(&key.as_str()) {
                continue;
            }
            let placeholder = match type_of(property) {
                "integer" | "number" => json!(0),
                "boolean" => json!(true),
                "array" => json!([]),
                _ => json!("..."),
            };
            object.insert(key.clone(), placeholder);
        }
    }
    call.to_string()
}

struct UnknownTool(String);

#[async_trait::async_trait]
impl<I> AgentTool<I> for UnknownTool {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed("unknown")
    }
    fn description(&self) -> Cow<'static, str> {
        Cow::Borrowed("")
    }
    fn input_schema(&self) -> Value {
        Value::Null
    }
    fn class(&self) -> crate::policy::ToolClass {
        // It only answers that the tool does not exist.
        crate::policy::ToolClass::Read
    }
    async fn run(&self, _ctx: &crate::ToolContext<'_>, _args: Value) -> crate::ToolOutcome<I> {
        crate::ToolOutcome::error_of(
            crate::CallOutcome::UnknownTool,
            "Could not call tool",
            &self.0,
        )
    }
}
