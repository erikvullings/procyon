//! The tools one agent offers, and what the model is told about them: either a generated prompt
//! section (text protocol) or a list of specs for an endpoint that calls tools natively.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde_json::{Value, json};

use crate::intern::intern;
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
    pub name: &'static str,
    /// What it does.
    pub description: &'static str,
    /// JSON Schema of its arguments.
    pub schema: Value,
}

struct Entry<I> {
    tool: Arc<dyn AgentTool<I>>,
    /// Built once at registration: the schema is needed for every prompt and request. Its name is
    /// the wire name, which is what the model is told.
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
    tools: BTreeMap<&'static str, Entry<I>>,
    /// Wire name to tool name, for the tools whose wire name differs from their name.
    by_wire: BTreeMap<&'static str, &'static str>,
    /// Tools the model is not told about; a call to one is still understood and run.
    hidden: BTreeSet<&'static str>,
}

impl<I> Default for ToolRegistry<I> {
    fn default() -> Self {
        Self {
            tools: BTreeMap::new(),
            by_wire: BTreeMap::new(),
            hidden: BTreeSet::new(),
        }
    }
}

impl<I> Clone for ToolRegistry<I> {
    fn clone(&self) -> Self {
        Self {
            tools: self.tools.clone(),
            by_wire: self.by_wire.clone(),
            hidden: self.hidden.clone(),
        }
    }
}

/// Most characters of a tool name that every native endpoint accepts.
const MAX_WIRE_NAME_CHARS: usize = 64;

/// A tool name as native endpoints accept it: letters, digits, `_` and `-`, at most 64 characters.
/// A dot becomes `__`, any other character `_`, and a name that is too long keeps its start and a
/// hash of the whole. A name that already fits is unchanged.
pub(crate) fn wire_name(name: &str) -> String {
    let mut wire = String::with_capacity(name.len());
    for character in name.chars() {
        match character {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '_' | '-' => wire.push(character),
            '.' => wire.push_str("__"),
            _ => wire.push('_'),
        }
    }
    if wire.chars().count() > MAX_WIRE_NAME_CHARS {
        let start: String = wire.chars().take(MAX_WIRE_NAME_CHARS - 9).collect();
        wire = format!("{start}_{:08x}", fnv(name));
    }
    wire
}

/// A small stable hash, so a shortened name is the same every time.
fn fnv(text: &str) -> u32 {
    text.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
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
        let name = tool.name();
        self.remove(name);
        let wire = self.free_wire_name(name);
        if wire != name {
            self.by_wire.insert(wire, name);
        }
        let spec = ToolSpec {
            name: wire,
            description: tool.description(),
            schema: tool.input_schema(),
        };
        self.tools.insert(
            name,
            Entry {
                tool: Arc::new(tool),
                spec,
            },
        );
        self
    }

    /// The wire name for a tool called `name`: `name` when every endpoint accepts it, else a
    /// sanitised form no other tool uses.
    pub(crate) fn free_wire_name(&self, name: &'static str) -> &'static str {
        let wire = wire_name(name);
        let taken = |wire: &str| {
            (wire != name && self.tools.contains_key(wire))
                || self.by_wire.get(wire).is_some_and(|owner| *owner != name)
        };
        if !taken(&wire) {
            return intern(&wire);
        }
        let hash = format!("{:08x}", fnv(name));
        let base: String = wire.chars().take(MAX_WIRE_NAME_CHARS - 9).collect();
        intern(&format!("{base}_{hash}"))
    }

    /// The registered name a model's name stands for. The wire name wins: it is what the model was
    /// told, so it must mean the tool it was given for, even when another tool is really called
    /// that. A tool's own name works too, for a model that uses it.
    fn resolve(&self, name: &str) -> Option<&'static str> {
        if let Some(registered) = self.by_wire.get(name) {
            return Some(registered);
        }
        self.tools
            .get_key_value(name)
            .map(|(registered, _)| *registered)
    }

    /// Replaces what the model is told a tool does, for a host that knows more (say, which
    /// document formats its file reader converts); `false` when no such tool is registered.
    pub fn describe(&mut self, name: &str, description: &'static str) -> bool {
        match self.tools.get_mut(name) {
            Some(entry) => {
                entry.spec.description = description;
                true
            }
            None => false,
        }
    }

    /// Stops telling the model about a tool, or starts again. A hidden tool stays registered, so a
    /// call to it is still understood and answered by the tool (for example "changing files is
    /// turned off") rather than reported as unknown. `false` when no such tool is registered.
    pub fn set_hidden(&mut self, name: &str, hidden: bool) -> bool {
        let Some(registered) = self.tools.get_key_value(name).map(|(key, _)| *key) else {
            return false;
        };
        if hidden {
            self.hidden.insert(registered);
        } else {
            self.hidden.remove(registered);
        }
        true
    }

    /// The tools the model is told about.
    fn visible(&self) -> impl Iterator<Item = &Entry<I>> {
        self.tools
            .iter()
            .filter(|(name, _)| !self.hidden.contains(*name))
            .map(|(_, entry)| entry)
    }

    /// Removes a tool; `true` when there was one.
    pub fn remove(&mut self, name: &str) -> bool {
        let Some(entry) = self.tools.remove(name) else {
            return false;
        };
        self.by_wire.remove(entry.spec.name);
        true
    }

    /// Whether a tool of that name is registered.
    pub fn contains(&self, name: &str) -> bool {
        self.tools.contains_key(name)
    }

    /// The registered tool names, sorted.
    pub fn names(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.tools.keys().copied()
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

    fn parse_calls(&self, reply: &str, max: usize, report_unknown: bool) -> Vec<ParsedCall<I>> {
        let known = |name: &str| self.resolve(name).is_some();
        parse_calls(reply, &known, max, report_unknown)
            .into_iter()
            .filter_map(|RawCall { id, name, args }| {
                let tool = if let Some(entry) = self
                    .resolve(&name)
                    .and_then(|registered| self.tools.get(registered))
                {
                    Arc::clone(&entry.tool)
                } else if report_unknown {
                    let suggestion = closest_name(&name, self.names())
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
                })
            })
            .collect()
    }

    /// The visible tools as specs, for an endpoint that calls tools natively.
    pub fn specs(&self) -> Vec<ToolSpec> {
        self.visible().map(|entry| entry.spec.clone()).collect()
    }

    /// The prompt section that teaches the text protocol and describes every tool, generated from
    /// the registered definitions. Empty without tools.
    pub fn prompt_section(&self) -> String {
        if self.visible().next().is_none() {
            return String::new();
        }
        let mut text = format!("{TEXT_PROTOCOL}\nTools:");
        for entry in self.visible() {
            let ToolSpec {
                name,
                description,
                schema,
            } = &entry.spec;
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
/// skills catalogue for `request`. Empty sections are left out.
pub fn compose_system_prompt<I>(
    base: &str,
    registry: &ToolRegistry<I>,
    calling: ToolCalling,
    skills: &SkillCatalogue,
    request: &str,
) -> String {
    let mut prompt = base.trim_end().to_owned();
    for section in [registry.prompt_for(calling), skills.prompt_section(request)] {
        if !section.is_empty() {
            prompt.push_str("\n\n");
            prompt.push_str(&section);
        }
    }
    prompt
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
    fn name(&self) -> &'static str {
        "unknown"
    }
    fn description(&self) -> &'static str {
        ""
    }
    fn input_schema(&self) -> Value {
        Value::Null
    }
    async fn run(&self, _ctx: &crate::ToolContext<'_>, _args: Value) -> crate::ToolOutcome<I> {
        crate::ToolOutcome::error("Could not call tool", &self.0)
    }
}
