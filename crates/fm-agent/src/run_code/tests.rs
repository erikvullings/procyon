use std::borrow::Cow;

use serde_json::{Value, json};

use super::*;
use crate::policy::{Permission, PermissionRule};
use crate::skills::SkillCatalogue;
use crate::tool::{AgentTool, Typed};

/// Returns its `path` argument back; read-only.
struct Echo;

#[async_trait]
impl AgentTool<()> for Echo {
    fn name(&self) -> Cow<'static, str> {
        "echo".into()
    }
    fn description(&self) -> Cow<'static, str> {
        "Echo".into()
    }
    fn input_schema(&self) -> Value {
        json!({"type": "object", "properties": {"path": {"type": "string"}}})
    }
    fn effect(&self) -> ToolEffect {
        ToolEffect::ReadOnly
    }
    fn footprint(&self, args: &Value) -> Footprint {
        Footprint::reading(args["path"].as_str().unwrap_or("."))
    }
    async fn run(&self, _: &ToolContext<'_>, args: Value) -> ToolOutcome<()> {
        match args["path"].as_str() {
            Some("missing") => ToolOutcome::error("Echo", "no such file"),
            Some(path) => ToolOutcome::output("Echo", format!("echo:{path}")),
            None => ToolOutcome::error("Echo", "path needed"),
        }
    }
}

/// Changes something; exclusive.
struct Writer;

#[async_trait]
impl AgentTool<()> for Writer {
    fn name(&self) -> Cow<'static, str> {
        "write".into()
    }
    fn description(&self) -> Cow<'static, str> {
        "Write".into()
    }
    fn input_schema(&self) -> Value {
        json!({"type": "object"})
    }
    async fn run(&self, _: &ToolContext<'_>, _: Value) -> ToolOutcome<()> {
        ToolOutcome::output("Write", "written")
    }
}

fn tool(wall: Duration) -> RunCode<()> {
    let mut inner = ToolRegistry::new();
    inner.register(Echo).register(Writer);
    RunCode { inner, wall }
}

async fn run_with(code: &str, policy: Option<&Policy>, wall: Duration) -> ToolOutcome<()> {
    let skills = SkillCatalogue::default();
    let ctx = ToolContext {
        policy,
        ..ToolContext::new(&skills)
    };
    AgentTool::<()>::run(&Typed(tool(wall)), &ctx, json!({"code": code})).await
}

async fn run(code: &str) -> ToolOutcome<()> {
    run_with(code, None, Duration::from_secs(5)).await
}

#[tokio::test]
async fn a_script_filters_what_tools_return_and_hands_back_only_that() {
    let outcome = run(
        "['a', 'b', 'c'].map(n => tool('echo', {path: n})).filter(t => t !== 'echo:b').join(',')",
    )
    .await;
    let text = outcome.expect_text();
    assert!(text.starts_with("echo:a,echo:c\n"), "{text}");
    assert!(
        text.contains("[run_code made 3 calls: echo {\"path\":\"a\"}; echo"),
        "{text}"
    );
}

#[tokio::test]
async fn results_that_are_not_strings_come_back_as_json() {
    assert_eq!(
        run("({count: 2, names: ['x', 'y']})").await.expect_text(),
        r#"{"count":2,"names":["x","y"]}"#
    );
    assert_eq!(run("undefined").await.expect_text(), "undefined");
}

#[tokio::test]
async fn a_failed_call_throws_and_the_script_may_catch_it() {
    let caught =
        run("try { tool('echo', {path: 'missing'}) } catch (e) { 'caught: ' + e.message }")
            .await
            .expect_text();
    assert!(
        caught.starts_with("caught: ") && caught.contains("no such file"),
        "{caught}"
    );
    let uncaught = run("tool('echo', {path: 'missing'})").await.expect_text();
    assert!(uncaught.contains("script error"), "{uncaught}");
}

#[tokio::test]
async fn only_read_only_tools_may_be_called() {
    let text = run("try { tool('write', {}) } catch (e) { e.message }")
        .await
        .expect_text();
    assert!(text.contains("not read-only"), "{text}");
    let nested = run("try { tool('run_code', {code: '1'}) } catch (e) { e.message }")
        .await
        .expect_text();
    assert!(nested.contains("unknown tool"), "{nested}");
    let unknown = run("try { tool('nope', {}) } catch (e) { e.message }")
        .await
        .expect_text();
    assert!(unknown.contains("unknown tool"), "{unknown}");
}

#[tokio::test]
async fn paths_outside_the_folder_and_denied_calls_are_refused_like_direct_calls() {
    let outside = run("try { tool('echo', {path: '../secret'}) } catch (e) { e.message }")
        .await
        .expect_text();
    assert!(outside.contains("outside the working folder"), "{outside}");

    let policy = Policy {
        rules: vec![PermissionRule {
            tool: "echo".into(),
            pattern: Some("*.env".into()),
            permission: Permission::Deny,
        }],
        ..Policy::default()
    };
    let denied = run_with(
        "[tool('echo', {path: 'a.txt'}), (() => { try { return tool('echo', {path: 'prod.env'}) } catch (e) { return e.message } })()].join('|')",
        Some(&policy),
        Duration::from_secs(5),
    )
    .await
    .expect_text();
    assert!(
        denied.starts_with("echo:a.txt|echo is not allowed"),
        "{denied}"
    );
}

#[tokio::test]
async fn the_fifty_first_call_is_refused() {
    let text = run(
        "let last; try { for (let i = 0; i < 60; i++) tool('echo', {path: 'x'}); } catch (e) { last = e.message } last",
    )
    .await
    .expect_text();
    assert!(text.starts_with("more than 50 calls"), "{text}");
    assert!(text.contains("[run_code made 50 calls"), "{text}");
}

#[tokio::test]
async fn an_endless_loop_stops_at_the_time_limit() {
    let started = Instant::now();
    let text = run_with("while (true) {}", None, Duration::from_millis(300))
        .await
        .expect_text();
    assert!(text.contains("ran out of time"), "{text}");
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn a_syntax_error_and_a_huge_result_are_handled() {
    let text = run("let = ;").await.expect_text();
    assert!(text.contains("script error"), "{text}");
    let big = run("'x'.repeat(200000)").await.expect_text();
    assert!(
        big.contains("[The result was cut at 65536 bytes.]"),
        "{}",
        &big[big.len() - 80..]
    );
    assert!(big.len() < 70_000);
}

#[tokio::test]
async fn the_script_has_no_way_to_the_file_system() {
    let text =
        run("[typeof require, typeof process, typeof std, typeof os, typeof fetch].join(',')")
            .await
            .expect_text();
    assert_eq!(
        text.lines().next(),
        Some("undefined,undefined,undefined,undefined,undefined")
    );
}
