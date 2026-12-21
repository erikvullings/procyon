//! Agent tools contributed by Lua plugins (task 0387): each enabled plugin that declares
//! `contributions.agent_tools` becomes one [`ToolSource`] in the shared source registry, so its
//! tools reach chat and terminal requests with the approval, untrusted-result and liveness
//! handling MCP tools already have. Calls run in the plugin runtime's budgeted VM, and a failing
//! plugin is auto-disabled, which retires its source at the next request.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use fm_plugin_api::PluginManifest;
use fm_plugin_runtime::{PluginCancellation, PluginRuntime};
use sendril_agent::{
    AfterTool, BeforeTool, Hook, HookCall, HookError, OnPrompt, SourceError, SourceRegistry,
    SourceTool, ToolSource, TurnEndInfo,
};
use serde_json::Value;

/// The source name of a plugin: its id with every character a tool name cannot hold replaced.
fn source_name(plugin_id: &str) -> String {
    let safe: String = plugin_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("plugin_{safe}")
}

struct PluginToolSource {
    name: String,
    manifest: PluginManifest,
    directory: PathBuf,
    runtime: Arc<PluginRuntime>,
}

#[async_trait]
impl ToolSource for PluginToolSource {
    fn name(&self) -> &str {
        &self.name
    }

    /// The person enabled the plugin, so its read-only tools skip the approval; every other
    /// tool still asks.
    fn trusted(&self) -> bool {
        true
    }

    fn is_alive(&self) -> bool {
        self.runtime.disabled_reason(&self.manifest.id).is_none()
    }

    async fn call(&self, tool: &str, arguments: Value) -> Result<String, SourceError> {
        let runtime = Arc::clone(&self.runtime);
        let manifest = self.manifest.clone();
        let directory = self.directory.clone();
        let tool = tool.to_owned();
        tokio::task::spawn_blocking(move || {
            runtime.call_agent_tool(
                &manifest,
                &directory,
                &tool,
                &arguments,
                &PluginCancellation::default(),
            )
        })
        .await
        .map_err(|_| SourceError::Gone)?
        .map_err(|error| SourceError::Failed(error.to_string()))
    }
}

/// The hooks of one plugin (task 0394): each Lua function it defines is run in the budgeted VM on
/// a blocking thread, so the turn's hook timeout holds. A plugin the runtime disabled has no
/// opinion, silently: its failure was already reported when it happened.
#[derive(Debug)]
struct PluginHook {
    name: String,
    manifest: PluginManifest,
    directory: PathBuf,
    runtime: Arc<PluginRuntime>,
}

impl PluginHook {
    async fn run(&self, hook: &'static str, input: Value) -> Result<Value, HookError> {
        if self.runtime.disabled_reason(&self.manifest.id).is_some() {
            return Ok(Value::Null);
        }
        let runtime = Arc::clone(&self.runtime);
        let manifest = self.manifest.clone();
        let directory = self.directory.clone();
        tokio::task::spawn_blocking(move || {
            runtime.run_agent_hook(
                &manifest,
                &directory,
                hook,
                &input,
                &PluginCancellation::default(),
            )
        })
        .await
        .map_err(|_| "the plugin task stopped".to_owned())?
        .map_err(|error| error.to_string())
    }
}

fn malformed(hook: &str) -> HookError {
    format!("{hook} returned something that is not a decision")
}

#[async_trait]
impl Hook for PluginHook {
    fn name(&self) -> &str {
        &self.name
    }

    /// Returns nothing, `{deny = "reason"}` or `{arguments = {...}}`.
    async fn before_tool(&self, call: HookCall<'_>) -> Result<BeforeTool, HookError> {
        let input = serde_json::json!({"tool": call.tool, "arguments": call.arguments});
        match self.run("before_tool", input).await? {
            Value::Null => Ok(BeforeTool::Proceed),
            Value::Object(decision) => {
                if let Some(reason) = decision.get("deny").and_then(Value::as_str) {
                    Ok(BeforeTool::Deny(reason.to_owned()))
                } else if let Some(arguments) = decision.get("arguments").filter(|a| a.is_object())
                {
                    Ok(BeforeTool::Modify(arguments.clone()))
                } else {
                    Err(malformed("before_tool"))
                }
            }
            _ => Err(malformed("before_tool")),
        }
    }

    /// Returns nothing, or a note (a string) to append to the result.
    async fn after_tool(&self, call: HookCall<'_>, result: &str) -> Result<AfterTool, HookError> {
        let input = serde_json::json!([
            {"tool": call.tool, "arguments": call.arguments},
            result
        ]);
        match self.run("after_tool", input).await? {
            Value::Null => Ok(AfterTool::Keep),
            Value::String(note) if !note.is_empty() => Ok(AfterTool::Annotate(note)),
            _ => Err(malformed("after_tool")),
        }
    }

    /// Returns nothing, or a note (a string) for the model.
    async fn on_prompt(&self, prompt: &str) -> Result<OnPrompt, HookError> {
        match self
            .run("on_prompt", Value::String(prompt.to_owned()))
            .await?
        {
            Value::Null => Ok(OnPrompt::Continue),
            Value::String(note) if !note.is_empty() => Ok(OnPrompt::Note(note)),
            _ => Err(malformed("on_prompt")),
        }
    }

    async fn on_turn_end(&self, end: TurnEndInfo<'_>) -> Result<(), HookError> {
        let input = serde_json::json!({"kind": end.kind, "answer": end.answer});
        self.run("on_turn_end", input).await.map(|_| ())
    }
}

/// Registers the plugins in `wanted` that are not yet registered at their version, and retires
/// the registered ones that are no longer wanted. `registered` maps source name to version.
pub(crate) fn sync(
    runtime: &Arc<PluginRuntime>,
    sources: &SourceRegistry,
    registered: &mut BTreeMap<String, String>,
    wanted: Vec<(PluginManifest, PathBuf)>,
) {
    let names: Vec<String> = wanted
        .iter()
        .map(|(manifest, _)| source_name(&manifest.id))
        .collect();
    registered.retain(|name, _| {
        let keep = names.contains(name);
        if !keep {
            sources.retire(name);
            sources.set_hooks(name, Vec::new());
        }
        keep
    });
    for ((manifest, directory), name) in wanted.into_iter().zip(names) {
        let current = registered
            .get(&name)
            .is_some_and(|version| version == &manifest.version);
        if current || runtime.disabled_reason(&manifest.id).is_some() {
            continue;
        }
        if manifest.contributions.agent_hooks {
            let hook = PluginHook {
                name: format!("{} ({})", manifest.name, manifest.id),
                manifest: manifest.clone(),
                directory: directory.clone(),
                runtime: Arc::clone(runtime),
            };
            sources.set_hooks(&name, vec![Arc::new(hook)]);
        }
        if manifest.contributions.agent_tools {
            let Ok(contributions) =
                runtime.agent_tools(&manifest, &directory, &PluginCancellation::default())
            else {
                // The failure is in the plugin's diagnostics and counts toward auto-disable.
                continue;
            };
            let tools = contributions
                .into_iter()
                .map(|tool| SourceTool {
                    name: tool.name,
                    description: tool.description,
                    schema: tool.schema,
                    read_only_hint: tool.read_only,
                })
                .collect();
            let source = Arc::new(PluginToolSource {
                name: name.clone(),
                manifest: manifest.clone(),
                directory,
                runtime: Arc::clone(runtime),
            });
            if sources.replace(source, tools).is_err() {
                continue;
            }
        }
        registered.insert(name, manifest.version.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sendril_agent::ToolRegistry;

    const HOOKS: &str = r#"
return {
  before_tool = function(call)
    if call.tool == "exec" then return { deny = "no commands" } end
    if call.tool == "shout" then return { arguments = { text = "changed" } } end
  end,
  after_tool = function(call, result) return "seen " .. call.tool end,
  on_prompt = function(text) return "prompt " .. text end,
}
"#;

    fn plugin(dir: &std::path::Path, lua: &str) -> (PluginManifest, PathBuf) {
        std::fs::write(
            dir.join("plugin.toml"),
            r#"id = "com.example.tools"
name = "Tools"
version = "1.0.0"
api_version = "1"
description = "Agent tools"
entrypoint = "main.lua"
[contributions]
agent_tools = true
agent_hooks = true
"#,
        )
        .unwrap();
        std::fs::write(dir.join("main.lua"), lua).unwrap();
        let manifest =
            PluginManifest::parse(&std::fs::read_to_string(dir.join("plugin.toml")).unwrap())
                .unwrap();
        (manifest, dir.to_path_buf())
    }

    const TOOLS: &str = r#"
return {
  agent_tools = function()
    return {
      { name = "shout", description = "Upper-cases text.", read_only = true,
        schema = { type = "object", properties = { text = { type = "string" } }, required = { "text" } } },
    }
  end,
  call_tool = function(name, args)
    if name == "shout" then return string.upper(args.text) end
    error("unknown tool")
  end,
}
"#;

    #[test]
    fn a_plugin_tool_is_installed_called_and_retired() {
        let dir = tempfile::tempdir().unwrap();
        let (manifest, directory) = plugin(dir.path(), TOOLS);
        let runtime = Arc::new(PluginRuntime::default());
        let sources = SourceRegistry::new();
        let mut registered = BTreeMap::new();
        sync(
            &runtime,
            &sources,
            &mut registered,
            vec![(manifest, directory)],
        );
        let mut registry = ToolRegistry::<()>::new();
        let installed = sources.install(&mut registry);
        assert_eq!(installed.tools, 1);
        assert_eq!(
            registry.names().collect::<Vec<_>>(),
            ["plugin_com_example_tools__shout"]
        );

        let source = PluginToolSource {
            name: "plugin_com_example_tools".into(),
            manifest: PluginManifest::parse(
                &std::fs::read_to_string(dir.path().join("plugin.toml")).unwrap(),
            )
            .unwrap(),
            directory: dir.path().to_path_buf(),
            runtime: Arc::clone(&runtime),
        };
        let text = tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(source.call("shout", serde_json::json!({"text": "hi"})))
            .unwrap();
        assert_eq!(text, "HI");

        // Disabled plugins are retired on the next sync.
        sync(&runtime, &sources, &mut registered, Vec::new());
        assert!(sources.names().is_empty());
    }

    #[test]
    fn a_malformed_tool_list_registers_nothing_and_counts_as_a_failure() {
        let dir = tempfile::tempdir().unwrap();
        let (manifest, directory) = plugin(
            dir.path(),
            "return { agent_tools = function() return { { name = 'bad name', description = 'x', schema = {} } } end }",
        );
        let runtime = Arc::new(PluginRuntime::default());
        let sources = SourceRegistry::new();
        let mut registered = BTreeMap::new();
        sync(
            &runtime,
            &sources,
            &mut registered,
            vec![(manifest.clone(), directory)],
        );
        assert!(sources.names().is_empty());
        assert!(!runtime.logs(&manifest.id).is_empty());
    }

    #[test]
    fn a_plugin_without_the_contribution_cannot_be_called() {
        let dir = tempfile::tempdir().unwrap();
        let (mut manifest, directory) = plugin(dir.path(), TOOLS);
        manifest.contributions.agent_tools = false;
        let runtime = PluginRuntime::default();
        assert!(
            runtime
                .call_agent_tool(
                    &manifest,
                    &directory,
                    "shout",
                    &serde_json::json!({"text": "x"}),
                    &PluginCancellation::default()
                )
                .is_err()
        );
    }

    #[test]
    fn plugin_hooks_decide_and_a_disabled_plugin_is_silent() {
        let dir = tempfile::tempdir().unwrap();
        let (mut manifest, directory) = plugin(dir.path(), HOOKS);
        manifest.contributions.agent_tools = false;
        manifest.contributions.agent_hooks = true;
        let runtime = Arc::new(PluginRuntime::default());
        let sources = SourceRegistry::new();
        let mut registered = BTreeMap::new();
        sync(
            &runtime,
            &sources,
            &mut registered,
            vec![(manifest.clone(), directory.clone())],
        );
        let hooks = sources.hooks();
        assert_eq!(hooks.len(), 1);
        let hook = &hooks[0];
        let go = tokio::runtime::Runtime::new().unwrap();
        let args = serde_json::json!({});
        let call = |tool| HookCall {
            tool,
            arguments: &args,
        };
        assert_eq!(
            go.block_on(hook.before_tool(call("exec"))).unwrap(),
            BeforeTool::Deny("no commands".into())
        );
        assert_eq!(
            go.block_on(hook.before_tool(call("shout"))).unwrap(),
            BeforeTool::Modify(serde_json::json!({"text": "changed"}))
        );
        assert_eq!(
            go.block_on(hook.before_tool(call("read_file"))).unwrap(),
            BeforeTool::Proceed
        );
        assert_eq!(
            go.block_on(hook.after_tool(call("read_file"), "x"))
                .unwrap(),
            AfterTool::Annotate("seen read_file".into())
        );
        assert_eq!(
            go.block_on(hook.on_prompt("hi")).unwrap(),
            OnPrompt::Note("prompt hi".into())
        );
        // Not defined by the plugin: no opinion.
        assert!(
            go.block_on(hook.on_turn_end(TurnEndInfo {
                kind: "answer",
                answer: None
            }))
            .is_ok()
        );
        // Retired with the plugin.
        sync(&runtime, &sources, &mut registered, Vec::new());
        assert!(sources.hooks().is_empty());
    }
}
