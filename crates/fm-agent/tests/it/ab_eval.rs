//! Opt-in A/B evaluation of the harness against an OpenAI-compatible endpoint (task 0411): the
//! model runs live, the tools answer from recordings. See `sendril_agent::evaluation`.
//!
//! - `FM_AGENT_EVAL_URL`: the full chat completions URL; `FM_AGENT_EVAL_MODELS`: the first is used;
//!   `FM_AGENT_EVAL_API_KEY`: optional.
//! - `FM_AGENT_EVAL_TASKS`: a folder of task files (`{"name", "prompt", "grader", "budget"}`).
//! - `FM_AGENT_EVAL_RECORD`: a folder. When set, each task runs once with real, read-only tools
//!   over it and its recording is written into the task file.
//! - `FM_AGENT_EVAL_VARIANTS`: a JSON list of `{"name", "systemPrompt", "descriptions",
//!   "lessons", "dialect"}`, compared with the harness as it is.
//! - `FM_AGENT_EVAL_REPEAT`: runs per task and variant (default 3).
//!
//! ```sh
//! cargo test -p sendril-agent --test it ab_eval:: -- --ignored --nocapture
//! ```

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use async_trait::async_trait;
use sendril_agent::edit::EditFile;
use sendril_agent::evaluation::{EvalTask, LiveModel, Variant, accept, evaluate, record};
use sendril_agent::{
    Dialect, FileTools, Message, ModelReply, NativeCall, NoteProposal, SkillCatalogue, TokenUsage,
    ToolCalling, ToolContext, ToolOutput, ToolRegistry, ToolSpec, Typed, read_only_registry,
};
use serde::Deserialize;
use serde_json::{Value, json};

const PROMPT: &str = "Complete the requested task using the provided tools.";

struct Proposal;

impl From<NoteProposal> for Proposal {
    fn from(_: NoteProposal) -> Self {
        Self
    }
}

/// Read-only files below one folder, for recording.
struct Folder(PathBuf);

impl Folder {
    fn inside(&self, path: &str) -> Result<PathBuf, String> {
        let found = self
            .0
            .join(path)
            .canonicalize()
            .map_err(|error| error.to_string())?;
        if found.starts_with(&self.0) {
            Ok(found)
        } else {
            Err("that leaves the folder".to_owned())
        }
    }
}

#[async_trait]
impl FileTools for Folder {
    async fn list_dir(&self, path: &str) -> ToolOutput {
        let entries = self
            .inside(path)
            .and_then(|folder| std::fs::read_dir(folder).map_err(|error| error.to_string()));
        match entries {
            Ok(entries) => {
                let mut names: Vec<String> = entries
                    .flatten()
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .collect();
                names.sort();
                ToolOutput::new("List", names.join("\n"))
            }
            Err(error) => ToolOutput::error("List", error),
        }
    }

    async fn read_file(&self, path: &str, offset: usize) -> ToolOutput {
        let text = self
            .inside(path)
            .and_then(|file| std::fs::read_to_string(file).map_err(|error| error.to_string()));
        match text {
            Ok(text) => ToolOutput::new("Read", text.get(offset..).unwrap_or_default()),
            Err(error) => ToolOutput::error("Read", error),
        }
    }

    async fn grep(&self, _: &str, _: Option<&str>) -> ToolOutput {
        ToolOutput::error("Search", "searching is not available here; use read_file")
    }
}

struct Endpoint {
    url: String,
    api_key: String,
    model: String,
    body: tempfile::NamedTempFile,
}

fn wire(system: &str, messages: &[Message]) -> Vec<Value> {
    let mut wire = vec![json!({"role": "system", "content": system})];
    wire.extend(messages.iter().map(|message| match message {
        Message::User(text) | Message::Note(text) => json!({"role": "user", "content": text}),
        Message::Assistant { text, calls, .. } => {
            let mut message = json!({"role": "assistant", "content": Message::prose(text)});
            if !calls.is_empty() {
                message["tool_calls"] = calls
                    .iter()
                    .map(|call| {
                        json!({"id": call.id, "type": "function", "function":
                            {"name": call.name, "arguments": call.arguments.to_string()}})
                    })
                    .collect();
            }
            message
        }
        Message::ToolResult { call_id, text, .. } => {
            json!({"role": "tool", "tool_call_id": call_id, "content": text})
        }
    }));
    wire
}

#[async_trait]
impl LiveModel for Endpoint {
    fn calling(&self) -> ToolCalling {
        ToolCalling::Native
    }

    async fn reply(
        &mut self,
        system: &str,
        tools: &[ToolSpec],
        messages: &[Message],
    ) -> Result<(ModelReply, Option<TokenUsage>), String> {
        let tools: Vec<Value> = tools
            .iter()
            .map(|spec| {
                json!({"type": "function", "function":
                    {"name": spec.name, "description": spec.description, "parameters": spec.schema}})
            })
            .collect();
        let body = json!({"model": self.model, "tools": tools, "messages": wire(system, messages)});
        std::fs::write(self.body.path(), body.to_string()).map_err(|error| error.to_string())?;
        // The key goes in on standard input, so it shows in no process list.
        let mut child = Command::new("curl")
            .args([
                "-q",
                "--fail",
                "--silent",
                "--show-error",
                "--max-time",
                "600",
            ])
            .args([
                "--config",
                "-",
                "--header",
                "Content-Type: application/json",
            ])
            .arg("--data-binary")
            .arg(format!("@{}", self.body.path().display()))
            .arg("--")
            .arg(&self.url)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|error| error.to_string())?;
        if let Some(mut input) = child.stdin.take()
            && !self.api_key.is_empty()
        {
            let key = self.api_key.replace('\\', "\\\\").replace('"', "\\\"");
            writeln!(input, "header = \"Authorization: Bearer {key}\"")
                .map_err(|error| error.to_string())?;
        }
        let response = child
            .wait_with_output()
            .map_err(|error| error.to_string())?;
        if !response.status.success() {
            return Err(format!("curl exited with {}", response.status));
        }
        let response: Value =
            serde_json::from_slice(&response.stdout).map_err(|error| error.to_string())?;
        let message = response
            .pointer("/choices/0/message")
            .ok_or("missing completion message")?;
        let calls = message["tool_calls"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|call| {
                let arguments = call["function"]["arguments"].as_str().unwrap_or_default();
                NativeCall {
                    id: call["id"].as_str().unwrap_or_default().to_owned(),
                    name: call["function"]["name"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                    arguments: arguments.to_owned(),
                }
            })
            .collect();
        let reply = ModelReply {
            text: message["content"].as_str().unwrap_or_default().to_owned(),
            calls,
            ..ModelReply::default()
        };
        let usage = response["usage"]["prompt_tokens"]
            .as_u64()
            .map(|input| TokenUsage {
                input,
                output: response["usage"]["completion_tokens"].as_u64().unwrap_or(0),
                cached: 0,
            });
        Ok((reply, usage))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct VariantFile {
    name: String,
    system_prompt: Option<String>,
    #[serde(default)]
    descriptions: BTreeMap<String, String>,
    #[serde(default)]
    lessons: Vec<String>,
    dialect: Option<String>,
}

fn variants(path: Option<String>) -> Vec<Variant> {
    let mut all = vec![Variant {
        name: "baseline".to_owned(),
        ..Variant::default()
    }];
    let Some(path) = path else { return all };
    let text = std::fs::read_to_string(path).expect("variants file");
    let files: Vec<VariantFile> = serde_json::from_str(&text).expect("variants");
    all.extend(files.into_iter().map(|file| {
        Variant {
            dialect: file
                .dialect
                .map(|name| Dialect::named(&name).expect("a built-in dialect")),
            name: file.name,
            system_prompt: file.system_prompt,
            descriptions: file.descriptions,
            lessons: file.lessons,
            skills: None,
        }
    }));
    all
}

fn tasks(folder: &Path) -> Vec<(PathBuf, EvalTask)> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(folder)
        .expect("task folder")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let text = std::fs::read_to_string(&path).expect("task file");
            let task = serde_json::from_str(&text).expect("a task");
            (path, task)
        })
        .collect()
}

#[tokio::test]
#[ignore = "requires an explicitly configured real model endpoint"]
async fn ab_eval() {
    let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    let mut model = Endpoint {
        url: var("FM_AGENT_EVAL_URL").expect("set FM_AGENT_EVAL_URL"),
        model: var("FM_AGENT_EVAL_MODELS")
            .and_then(|models| {
                models
                    .split(',')
                    .next()
                    .map(|model| model.trim().to_owned())
            })
            .expect("set FM_AGENT_EVAL_MODELS"),
        api_key: var("FM_AGENT_EVAL_API_KEY").unwrap_or_default(),
        body: tempfile::NamedTempFile::new().expect("temp file"),
    };
    assert!(!model.api_key.contains(['\n', '\r']), "invalid API key");
    let mut registry: ToolRegistry<Proposal> = read_only_registry();
    registry.register(Typed(EditFile));
    let folder = var("FM_AGENT_EVAL_TASKS").expect("set FM_AGENT_EVAL_TASKS");
    let mut tasks = tasks(Path::new(&folder));
    assert!(!tasks.is_empty(), "no task files in {folder}");

    if let Some(workspace) = var("FM_AGENT_EVAL_RECORD") {
        let files = Folder(Path::new(&workspace).canonicalize().expect("workspace"));
        let skills = SkillCatalogue::default();
        let context = ToolContext {
            files: Some(&files),
            ..ToolContext::new(&skills)
        };
        for (path, task) in &mut tasks {
            task.recording = record(&task.prompt, &registry, &context, PROMPT, &mut model)
                .await
                .expect("a recorded run");
            // Refused when it holds anything that looks like a secret.
            task.recording
                .to_json()
                .expect("no secrets in the recording");
            let json = serde_json::to_string_pretty(task).expect("task");
            std::fs::write(&*path, json).expect("task file");
            println!(
                "recorded {}: {} calls",
                task.name,
                task.recording.calls.len()
            );
        }
        return;
    }

    let repetitions =
        var("FM_AGENT_EVAL_REPEAT").map_or(3, |text| text.parse().expect("FM_AGENT_EVAL_REPEAT"));
    let tasks: Vec<EvalTask> = tasks.into_iter().map(|(_, task)| task).collect();
    let variants = variants(var("FM_AGENT_EVAL_VARIANTS"));
    let reports = evaluate(
        &tasks,
        &registry,
        PROMPT,
        &variants,
        repetitions,
        &mut model,
    )
    .await;
    let baseline = &reports[0];
    for report in &reports {
        println!("{}", report.line(baseline));
        for error in report.runs.iter().filter_map(|run| run.error.as_deref()) {
            println!("  error: {error}");
        }
    }
    for report in &reports[1..] {
        match accept(baseline, report, 0.1) {
            Ok(()) => println!("{}: keep", report.name),
            Err(why) => println!("{}: do not keep, {why}", report.name),
        }
    }
}
