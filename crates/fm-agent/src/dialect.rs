//! Tool dialects (task 0423): the same tools under the names a model was trained on.
//!
//! A [`Dialect`] is data: for some canonical tools, the name to present, names for their
//! arguments and, optionally, another description. A [`ToolRegistry`](crate::ToolRegistry) with a
//! dialect advertises the presented names and resolves both those and the canonical ones back to
//! the canonical tool, so permission rules, footprints, hooks and friction statistics only ever
//! see canonical names. A dialect only renames: it cannot change what a tool does, so a tool
//! whose familiar namesake means something else is left out of it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::message::Message;

/// The Qwen Code names, drafted from `QwenLM/qwen-code` at commit
/// `647538cff35e18dcdda22cc4ff81b9e871e86c07` (`packages/core/src/tools`). Left out because they
/// mean something else: `grep_search` takes a regular expression (ours takes plain text), its
/// `timeout` is in milliseconds, and `todo_write` has other item fields. `read_file` is left as
/// it is: its `offset` counts lines there and bytes here.
const QWEN_CODE: &str = include_str!("dialects/qwen-code.json");

/// How one tool is presented.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialectTool {
    /// The presented name.
    pub name: String,
    /// Presented argument names, by canonical name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub arguments: BTreeMap<String, String>,
    /// A description in place of the tool's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// Presented names for tools.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dialect {
    /// The dialect's name.
    pub name: String,
    /// What is presented differently, by canonical tool name.
    #[serde(default)]
    pub tools: BTreeMap<String, DialectTool>,
}

impl Dialect {
    /// The name of the dialect that renames nothing.
    pub const CANONICAL: &str = "canonical";
    /// The dialects that come built in.
    pub const BUILT_IN: [&str; 2] = [Self::CANONICAL, "qwen-code"];

    /// The dialect that renames nothing.
    pub fn canonical() -> Self {
        Self {
            name: Self::CANONICAL.to_owned(),
            tools: BTreeMap::new(),
        }
    }

    /// The built-in dialect of `name`.
    pub fn named(name: &str) -> Option<Self> {
        match name {
            Self::CANONICAL => Some(Self::canonical()),
            // The data is part of the build, and a test parses it.
            "qwen-code" => serde_json::from_str(QWEN_CODE).ok(),
            _ => None,
        }
    }

    /// Whether it renames nothing.
    pub fn is_canonical(&self) -> bool {
        self.tools.is_empty()
    }

    /// The canonical name of the tool presented as `presented`.
    pub fn canonical_name(&self, presented: &str) -> Option<&str> {
        self.tools
            .iter()
            .find(|(_, tool)| tool.name == presented)
            .map(|(canonical, _)| canonical.as_str())
    }

    /// The name `canonical` is presented as.
    pub fn presented_name<'a>(&'a self, canonical: &'a str) -> &'a str {
        self.tools
            .get(canonical)
            .map_or(canonical, |tool| tool.name.as_str())
    }

    /// The description `canonical` is presented with, when the dialect has one.
    pub(crate) fn description(&self, canonical: &str) -> Option<&str> {
        self.tools.get(canonical)?.description.as_deref()
    }

    /// The arguments of a call of `canonical`, under their canonical names. A canonical name the
    /// call already has wins over a presented one.
    pub(crate) fn canonical_arguments(&self, canonical: &str, arguments: Value) -> Value {
        let Some(tool) = self.tools.get(canonical) else {
            return arguments;
        };
        let Value::Object(mut map) = arguments else {
            return arguments;
        };
        for (name, presented) in &tool.arguments {
            if !map.contains_key(name)
                && let Some(value) = map.remove(presented)
            {
                map.insert(name.clone(), value);
            }
        }
        Value::Object(map)
    }

    /// The arguments of a call of `canonical`, under the presented names.
    fn presented_arguments(&self, canonical: &str, arguments: &Value) -> Value {
        let (Some(tool), Value::Object(map)) = (self.tools.get(canonical), arguments) else {
            return arguments.clone();
        };
        Value::Object(renamed(tool, map))
    }

    /// The argument schema of `canonical` with the presented names.
    pub(crate) fn presented_schema(&self, canonical: &str, schema: &Value) -> Value {
        let Some(tool) = self.tools.get(canonical) else {
            return schema.clone();
        };
        let mut presented = schema.clone();
        if let Some(Value::Object(properties)) = schema.get("properties") {
            presented["properties"] = Value::Object(renamed(tool, properties));
        }
        if let Some(Value::Array(required)) = schema.get("required") {
            presented["required"] = required
                .iter()
                .map(|name| {
                    name.as_str()
                        .and_then(|name| tool.arguments.get(name))
                        .map_or_else(|| name.clone(), |new| Value::String(new.clone()))
                })
                .collect();
        }
        presented
    }

    /// The conversation as the model should read it back: the calls and results it made, under the
    /// presented names. For a host that sends the calls of earlier replies to a native endpoint.
    pub fn present(&self, messages: &[Message]) -> Vec<Message> {
        if self.is_canonical() {
            return messages.to_vec();
        }
        messages
            .iter()
            .cloned()
            .map(|mut message| {
                match &mut message {
                    Message::Assistant { calls, .. } => {
                        for call in calls {
                            call.arguments = self.presented_arguments(&call.name, &call.arguments);
                            call.name = self.presented_name(&call.name).to_owned();
                        }
                    }
                    Message::ToolResult { name, .. } => {
                        *name = self.presented_name(name).to_owned();
                    }
                    Message::User(_) | Message::Note(_) => {}
                }
                message
            })
            .collect()
    }
}

fn renamed(tool: &DialectTool, map: &Map<String, Value>) -> Map<String, Value> {
    map.iter()
        .map(|(name, value)| {
            let name = tool.arguments.get(name).unwrap_or(name);
            (name.clone(), value.clone())
        })
        .collect()
}

#[cfg(test)]
mod tests;
