//! `run_code` (task 0469): the model writes a short script that calls the read-only tools, filters
//! what they return and hands back a compact result, so that many lookups cost one round trip and
//! only the answer enters the context.
//!
//! The script runs in QuickJS, which has no file, network or process access of its own; its only
//! way out is `tool(name, args)`. Each such call is judged like a direct call: the tool must be
//! read-only, its paths pass the host's sandbox check, the turn's permission policy must allow it.
//! The script runs on its own thread; its calls cross a channel to the async side, which runs them
//! with the turn's [`ToolContext`].

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use rquickjs::{Context, Runtime, function::Func};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};

use crate::footprint::Footprint;
use crate::policy::{CallFacts, ToolClass, Verdict};
use crate::registry::ToolRegistry;
use crate::text::truncate_to_bytes;
use crate::tool::{ToolContext, ToolEffect, ToolOutcome, ToolOutput, TypedTool};

/// Longest a script may run, calls included.
pub(crate) const MAX_WALL: Duration = Duration::from_secs(10);
/// Most memory the script's engine may use.
pub(crate) const MAX_MEMORY: usize = 64 * 1024 * 1024;
/// Most tool calls one script may make.
pub(crate) const MAX_INNER_CALLS: usize = 50;
/// Most bytes of result the model gets back.
pub(crate) const MAX_OUTPUT_BYTES: usize = 64 * 1024;
/// Most bytes all the tool results of one script may add up to: the script holds them in memory,
/// so fifty calls of a tool that returns its own maximum would otherwise fill it.
pub(crate) const MAX_INNER_BYTES: usize = 8 * 1024 * 1024;

/// The tool's arguments.
#[derive(Debug, Deserialize, JsonSchema)]
pub(crate) struct RunCodeArgs {
    /// JavaScript. Its last expression is the result (a string as it is, anything else as JSON).
    code: String,
}

/// One call a script made, crossing to the async side.
struct InnerRequest {
    name: String,
    args: String,
    reply: std::sync::mpsc::Sender<Result<String, String>>,
}

/// `run_code`, with the read-only tools it may call: the registry as it was when the pack ran.
pub(crate) struct RunCode<I> {
    inner: ToolRegistry<I>,
    /// Longest the script may run.
    wall: Duration,
}

impl<I> RunCode<I> {
    pub(crate) fn new(inner: ToolRegistry<I>) -> Self {
        Self {
            inner,
            wall: MAX_WALL,
        }
    }
}

const DESCRIPTION: &str = "Runs a short JavaScript program that calls read-only tools and returns \
    only what you compute. Use it to look at many files and filter before anything enters the \
    conversation. `tool(name, args)` calls a read-only tool (read_file, grep, glob, list_dir, ...) \
    and returns its text; it throws when the call is refused. The last expression is the result. \
    Example: `const files = tool('glob', {pattern: 'src/**/*.rs'}).split('\\n'); \
    files.filter(f => tool('read_file', {path: f}).includes('unsafe')).join('\\n')`. At most 50 \
    calls and 10 seconds; no files, network or writes of its own.";

#[async_trait]
impl<I: Send + 'static> TypedTool<I> for RunCode<I> {
    type Args = RunCodeArgs;

    fn name(&self) -> &'static str {
        "run_code"
    }

    fn description(&self) -> &'static str {
        DESCRIPTION
    }

    fn effect(&self) -> ToolEffect {
        ToolEffect::ReadOnly
    }

    fn footprint(&self, _args: &RunCodeArgs) -> Footprint {
        Footprint::for_effect(ToolEffect::ReadOnly)
    }

    fn class(&self) -> ToolClass {
        ToolClass::Read
    }

    async fn run_typed(&self, ctx: &ToolContext<'_>, args: RunCodeArgs) -> ToolOutcome<I> {
        const STEP: &str = "Ran a script";
        let deadline = Instant::now() + self.wall;
        let (requests, mut incoming) = mpsc::unbounded_channel::<InnerRequest>();
        let (done, finished) = oneshot::channel::<Result<String, String>>();
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let spawned = std::thread::Builder::new()
            .name("run_code".into())
            .spawn(move || {
                // The receiver is gone only when the call was dropped; no one wants the result then.
                let _ = done.send(execute(&args.code, requests, deadline, &thread_stop));
            });
        if let Err(error) = spawned {
            return ToolOutcome::error(STEP, format!("could not start the script: {error}"));
        }
        let mut log: Vec<String> = Vec::new();
        let mut received = 0_usize;
        loop {
            match tokio::time::timeout_at(deadline.into(), incoming.recv()).await {
                Ok(Some(request)) => {
                    ctx.report(format!("run_code: {}", request.name));
                    log.push(self.describe_call(&request.name));
                    let outcome = tokio::time::timeout_at(
                        deadline.into(),
                        self.call_inner(ctx, &request.name, &request.args),
                    )
                    .await
                    .unwrap_or_else(|_| Err("the script ran out of time".to_owned()))
                    .and_then(|text| {
                        received += text.len();
                        if received > MAX_INNER_BYTES {
                            Err(format!(
                                "the calls returned more than {MAX_INNER_BYTES} bytes together"
                            ))
                        } else {
                            Ok(text)
                        }
                    });
                    // The script thread is waiting for this answer, or has given up.
                    let _ = request.reply.send(outcome);
                }
                Ok(None) => break,
                Err(_) => {
                    stop.store(true, Ordering::Relaxed);
                    break;
                }
            }
        }
        let result = match finished.await {
            Ok(result) => result,
            Err(_) => Err("the script stopped without a result".to_owned()),
        };
        let footer = if log.is_empty() {
            String::new()
        } else {
            // Tool names only: the arguments are the model's own and may hold what a filter would
            // have removed from a result.
            format!("\n[run_code made {} calls: {}]", log.len(), log.join(", "))
        };
        match result {
            Ok(text) => {
                let shown = truncate_to_bytes(&text, MAX_OUTPUT_BYTES);
                let cut = if shown.len() < text.len() {
                    format!("\n[The result was cut at {MAX_OUTPUT_BYTES} bytes.]")
                } else {
                    String::new()
                };
                ToolOutcome::output(STEP, format!("{shown}{cut}{footer}"))
            }
            Err(message) => ToolOutcome::error(STEP, format!("{message}{footer}")),
        }
    }
}

impl<I: Send + 'static> RunCode<I> {
    /// A call as one entry of the log the model sees: the name of a tool this script may call, or
    /// `?` for a name it made up.
    fn describe_call(&self, name: &str) -> String {
        if self.inner.tool(name).is_some() {
            name.to_owned()
        } else {
            "?".to_owned()
        }
    }

    /// One call of the script, judged like a direct call.
    async fn call_inner(
        &self,
        ctx: &ToolContext<'_>,
        name: &str,
        arguments: &str,
    ) -> Result<String, String> {
        let tool = self
            .inner
            .tool(name)
            .filter(|_| name != "run_code")
            .ok_or_else(|| format!("unknown tool {name:?}"))?;
        if tool.effect() != ToolEffect::ReadOnly {
            return Err(format!(
                "{name} is not read-only; run_code may call only read-only tools"
            ));
        }
        let args: Value = serde_json::from_str(arguments)
            .map_err(|error| format!("the arguments of {name} are not JSON: {error}"))?;
        let args = tool
            .normalize_arguments(args)
            .map_err(|error| format!("{name}: {error}"))?;
        let footprint = tool.footprint(&args);
        crate::turn::checked_scope(ctx, footprint.reads).await?;
        crate::turn::checked_scope(ctx, footprint.writes).await?;
        let subjects = tool.subjects(&args);
        // A host that runs `run_code` without a permission policy has nothing to judge the inner
        // calls by; refusing is safer than judging them by a default the host never chose.
        let policy = ctx.policy.ok_or_else(|| {
            "run_code needs a permission policy, and this turn has none".to_owned()
        })?;
        let verdict = policy.decide(CallFacts {
            tool: name,
            class: tool.class(),
            effect: tool.effect(),
            subjects: &subjects,
            sandboxed: false,
        });
        match verdict {
            Verdict::Allow => {}
            Verdict::Ask => {
                let request = crate::policy::PermissionRequest {
                    tool: name,
                    subjects: &subjects,
                    arguments: &args,
                };
                let allowed = match ctx.permission_gate {
                    Some(gate) => gate.allow(ctx, request).await,
                    None => false,
                };
                if !allowed {
                    return Err(format!("the person did not allow {name}"));
                }
            }
            Verdict::Deny(reason) => return Err(format!("{name} is not allowed: {reason}")),
        }
        // The verdict above is the loop's own: `Allow`, or `Ask` the person granted. `approved` says
        // exactly that to a tool that would otherwise ask again, and nothing else of `ctx` changes.
        let call_ctx = ToolContext {
            approved: true,
            ..*ctx
        };
        let filter = |text: String| match ctx.result_filter {
            Some(filter) => filter.apply(&text),
            None => text,
        };
        match tool.run(&call_ctx, args).await {
            ToolOutcome::Output(ToolOutput { text, kind, .. }) if !kind.is_ok() => {
                Err(filter(text))
            }
            ToolOutcome::Output(output) => Ok(filter(output.text)),
            ToolOutcome::Interrupt(_) => Err(format!("{name} needs the person; not allowed here")),
        }
    }
}

/// Runs `code` on this thread; every `tool(...)` call goes through `requests`.
fn execute(
    code: &str,
    requests: mpsc::UnboundedSender<InnerRequest>,
    deadline: Instant,
    stop: &Arc<AtomicBool>,
) -> Result<String, String> {
    let runtime = Runtime::new().map_err(|error| error.to_string())?;
    runtime.set_memory_limit(MAX_MEMORY);
    let interrupt_stop = Arc::clone(stop);
    runtime.set_interrupt_handler(Some(Box::new(move || {
        interrupt_stop.load(Ordering::Relaxed) || Instant::now() >= deadline
    })));
    let context = Context::full(&runtime).map_err(|error| error.to_string())?;
    let calls = Arc::new(AtomicUsize::new(0));
    let result = context.with(|ctx| -> Result<String, String> {
        let bridge = {
            let calls = Arc::clone(&calls);
            Func::new(move |name: String, args: String| -> String {
                // The answer is `{"ok": text}` or `{"err": message}`; the prelude throws the latter.
                let answer = |outcome: Result<String, String>| {
                    match outcome {
                        Ok(text) => serde_json::json!({ "ok": text }),
                        Err(message) => serde_json::json!({ "err": message }),
                    }
                    .to_string()
                };
                if calls.fetch_add(1, Ordering::Relaxed) >= MAX_INNER_CALLS {
                    return answer(Err(format!("more than {MAX_INNER_CALLS} calls")));
                }
                let (reply, response) = std::sync::mpsc::channel();
                if requests.send(InnerRequest { name, args, reply }).is_err() {
                    return answer(Err("the turn has ended".to_owned()));
                }
                let wait = deadline.saturating_duration_since(Instant::now());
                answer(
                    response
                        .recv_timeout(wait)
                        .unwrap_or_else(|_| Err("the script ran out of time".to_owned())),
                )
            })
        };
        let globals = ctx.globals();
        globals
            .set("__tool", bridge)
            .map_err(|error| error.to_string())?;
        ctx.eval::<(), _>(
            "globalThis.tool = (name, args) => { \
             const r = JSON.parse(__tool(String(name), JSON.stringify(args ?? {}))); \
             if ('err' in r) throw new Error(r.err); \
             return r.ok; };",
        )
        .map_err(|error| diagnostic(&ctx, &error))?;
        let value: rquickjs::Value<'_> = ctx
            .eval(code.as_bytes().to_vec())
            .map_err(|error| diagnostic(&ctx, &error))?;
        if let Some(text) = value.as_string() {
            return text.to_string().map_err(|error| error.to_string());
        }
        if value.is_undefined() {
            return Ok("undefined".to_owned());
        }
        let json = ctx
            .json_stringify(value)
            .map_err(|error| diagnostic(&ctx, &error))?;
        match json {
            Some(text) => text.to_string().map_err(|error| error.to_string()),
            None => Ok("undefined".to_owned()),
        }
    });
    if Instant::now() >= deadline || stop.load(Ordering::Relaxed) {
        return Err("the script ran out of time".to_owned());
    }
    result
}

/// What went wrong in a script, as one line for the model.
fn diagnostic(ctx: &rquickjs::Ctx<'_>, error: &rquickjs::Error) -> String {
    if !error.is_exception() {
        return error.to_string();
    }
    let exception = ctx.catch();
    if let Some(object) = exception.as_object()
        && let Ok(message) = object.get::<_, String>("message")
    {
        return format!("script error: {}", truncate_to_bytes(&message, 400));
    }
    if let Some(text) = exception.as_string().and_then(|text| text.to_string().ok()) {
        return format!("script error: {}", truncate_to_bytes(&text, 400));
    }
    "script error".to_owned()
}

#[cfg(test)]
mod tests;
