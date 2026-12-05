//! Agent tools contributed by Lua plugins (task 0387): each enabled plugin that declares
//! `contributions.agent_tools` becomes one [`ToolSource`] in the shared source registry, so its
//! tools reach chat and terminal requests with the approval, untrusted-result and liveness
//! handling MCP tools already have. Calls run in the plugin runtime's budgeted VM, and a failing
//! plugin is auto-disabled, which retires its source at the next request.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use fm_agent::{SourceError, SourceRegistry, SourceTool, ToolSource};
use fm_plugin_api::PluginManifest;
use fm_plugin_runtime::{PluginCancellation, PluginRuntime};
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
        }
        keep
    });
    for ((manifest, directory), name) in wanted.into_iter().zip(names) {
        let current = registered
            .get(&name)
            .is_some_and(|version| version == &manifest.version && sources.names().contains(&name));
        if current || runtime.disabled_reason(&manifest.id).is_some() {
            continue;
        }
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
        let version = manifest.version.clone();
        let source = Arc::new(PluginToolSource {
            name: name.clone(),
            manifest,
            directory,
            runtime: Arc::clone(runtime),
        });
        if sources.replace(source, tools).is_ok() {
            registered.insert(name, version);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_agent::ToolRegistry;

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
}
