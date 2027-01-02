use std::time::Duration;

use serde_json::json;

use super::*;
use crate::edit::EditMatch;
use crate::{CallOutcome, CallReport, TokenUsage, ToolCallRecord, TurnEvent, UsageReport};

fn agent() -> AgentInfo {
    AgentInfo {
        name: "procyon".to_owned(),
        version: "1.2.3".to_owned(),
        model_name: Some("local-model".to_owned()),
    }
}

fn usage(input: u64, output: u64, cached: u64) -> TurnEvent {
    let call = TokenUsage {
        input,
        output,
        cached,
    };
    TurnEvent::Usage(UsageReport {
        call,
        turn: call,
        estimated: false,
    })
}

fn call_event(id: &str, name: &str, outcome: CallOutcome, result: &str) -> TurnEvent {
    TurnEvent::Call(CallReport {
        call: ToolCallRecord {
            id: id.to_owned(),
            name: name.to_owned(),
            arguments: json!({"path": "a.txt"}),
        },
        outcome,
        duration: Duration::from_millis(12),
        result: result.to_owned(),
        result_bytes: result.len(),
        edit_tier: (name == "edit_file").then_some(EditMatch::Indentation),
        repairs: Vec::new(),
        renamed: Vec::new(),
        repeats_previous: false,
    })
}

/// A user question, one reply with two calls (one fails), and a final answer.
fn session() -> Trajectory {
    let mut recorder = TrajectoryRecorder::new("session-1", agent());
    recorder.user_message("Fix a.txt");
    for event in [
        TurnEvent::Line("Looking.".to_owned()),
        usage(100, 10, 40),
        call_event("c1", "read_file", CallOutcome::Ok, "text"),
        call_event(
            "c2",
            "edit_file",
            CallOutcome::EditNoMatch,
            "Error: not found",
        ),
        TurnEvent::Steered("also b.txt".to_owned()),
        TurnEvent::Line("Fixed.".to_owned()),
        usage(150, 5, 100),
    ] {
        recorder.observe(&event);
    }
    recorder.compaction("Summarised 6 earlier messages");
    recorder.finish(TrajectoryEnd::Answer("Fixed.".to_owned()))
}

#[test]
fn a_turn_becomes_events_in_the_order_they_happened() {
    let kinds: Vec<&str> = session()
        .events
        .iter()
        .map(|timed| timed.event.kind())
        .collect();
    assert_eq!(
        kinds,
        [
            "user",
            "model",
            "call",
            "call",
            "steered",
            "model",
            "compaction",
            "end"
        ]
    );
}

#[test]
fn the_text_of_a_model_call_is_the_lines_before_its_usage() {
    let trajectory = session();
    let TrajectoryEvent::Model { message, usage, .. } = &trajectory.events[1].event else {
        panic!("{:?}", trajectory.events[1]);
    };
    assert_eq!(message, "Looking.");
    assert_eq!((usage.input, usage.output, usage.cached), (100, 10, 40));
}

#[test]
fn lines_released_after_the_usage_still_belong_to_that_call() {
    let mut recorder = TrajectoryRecorder::new("s", agent());
    recorder.observe(&usage(1, 1, 0));
    recorder.observe(&TurnEvent::Line("held line".to_owned()));
    let trajectory = recorder.finish(TrajectoryEnd::Answer("held line".to_owned()));
    let TrajectoryEvent::Model { message, .. } = &trajectory.events[0].event else {
        panic!("{:?}", trajectory.events[0]);
    };
    assert_eq!(message, "held line");
}

#[test]
fn jsonl_is_one_event_per_line_and_reads_back_the_same() {
    let trajectory = session();
    let text = trajectory.to_jsonl();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), trajectory.events.len() + 1);
    let header: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(header["type"], "session");
    assert_eq!(header["session_id"], "session-1");
    for line in &lines {
        serde_json::from_str::<serde_json::Value>(line).unwrap();
    }
    assert_eq!(Trajectory::from_jsonl(&text).unwrap(), trajectory);
}

#[test]
fn a_file_that_is_not_a_trajectory_is_refused() {
    assert!(Trajectory::from_jsonl("").is_err());
    assert!(Trajectory::from_jsonl("{\"type\":\"user\",\"text\":\"x\"}").is_err());
}

#[test]
fn totals_sum_the_calls_and_count_outcomes() {
    let totals = session().totals();
    assert_eq!(
        totals.usage,
        TokenUsage {
            input: 250,
            output: 15,
            cached: 140
        }
    );
    assert_eq!(totals.model_calls, 2);
    assert_eq!(totals.calls, 2);
    assert_eq!(totals.outcomes.get(&CallOutcome::Ok), Some(&1));
    assert_eq!(totals.outcomes.get(&CallOutcome::EditNoMatch), Some(&1));
}

#[test]
fn the_atif_export_follows_the_harbor_shape() {
    let atif = serde_json::to_value(session().to_atif()).unwrap();
    assert_eq!(atif["schema_version"], "ATIF-v1.8");
    assert_eq!(atif["session_id"], "session-1");
    assert_eq!(atif["agent"]["name"], "procyon");
    assert_eq!(atif["agent"]["version"], "1.2.3");
    assert_eq!(atif["agent"]["model_name"], "local-model");
    let steps = atif["steps"].as_array().unwrap();
    // user, agent (with both calls), steering as a user step, final agent step, compaction.
    let sources: Vec<&str> = steps
        .iter()
        .map(|step| step["source"].as_str().unwrap())
        .collect();
    assert_eq!(sources, ["user", "agent", "user", "agent", "system"]);
    for (index, step) in steps.iter().enumerate() {
        assert_eq!(step["step_id"], index + 1);
        assert!(step["timestamp"].as_str().unwrap().ends_with('Z'));
    }
    let agent_step = &steps[1];
    assert_eq!(agent_step["message"], "Looking.");
    assert_eq!(agent_step["tool_calls"][0]["tool_call_id"], "c1");
    assert_eq!(agent_step["tool_calls"][0]["function_name"], "read_file");
    assert_eq!(
        agent_step["tool_calls"][1]["arguments"],
        json!({"path": "a.txt"})
    );
    assert_eq!(
        agent_step["observation"]["results"][0]["source_call_id"],
        "c1"
    );
    assert_eq!(agent_step["observation"]["results"][0]["content"], "text");
    assert_eq!(
        agent_step["observation"]["results"][1]["source_call_id"],
        "c2"
    );
    assert_eq!(
        agent_step["observation"]["results"][1]["extra"],
        json!({
            "outcome": "edit_no_match",
            "duration_ms": 12,
            "result_bytes": 16,
            "edit_tier": "indentation"
        })
    );
    assert_eq!(agent_step["metrics"]["prompt_tokens"], 100);
    assert_eq!(agent_step["metrics"]["completion_tokens"], 10);
    assert_eq!(agent_step["metrics"]["cached_tokens"], 40);
    assert_eq!(steps[2]["message"], "also b.txt");
    assert_eq!(steps[4]["message"], "Summarised 6 earlier messages");
    assert!(steps[0].get("tool_calls").is_none());
    assert_eq!(
        atif["final_metrics"],
        json!({
            "total_prompt_tokens": 250,
            "total_completion_tokens": 15,
            "total_cached_tokens": 140,
            "total_steps": 5
        })
    );
    assert_eq!(atif["extra"]["end"]["kind"], "answer");
    assert_eq!(atif["extra"]["outcomes"]["edit_no_match"], 1);
}

#[test]
fn a_run_that_did_not_answer_says_how_it_ended() {
    let mut recorder = TrajectoryRecorder::new("s", agent());
    recorder.user_message("hi");
    let trajectory = recorder.finish(TrajectoryEnd::StepLimit);
    let atif = serde_json::to_value(trajectory.to_atif()).unwrap();
    let steps = atif["steps"].as_array().unwrap();
    assert_eq!(steps.last().unwrap()["source"], "system");
    assert_eq!(atif["extra"]["end"]["kind"], "step_limit");
}

#[test]
fn timestamps_are_utc_iso_8601_with_milliseconds() {
    assert_eq!(rfc3339(0), "1970-01-01T00:00:00.000Z");
    assert_eq!(rfc3339(1_700_000_000_123), "2023-11-14T22:13:20.123Z");
    // A leap day.
    assert_eq!(rfc3339(1_709_164_800_000), "2024-02-29T00:00:00.000Z");
}

/// The rules of Harbor's ATIF validator (`harbor.utils.trajectory_validator` and the Pydantic
/// models under `harbor/models/trajectories`, read 2026-12-08), ported so a change to the export
/// cannot drift from them unnoticed: every model forbids undeclared fields, step ids run 1..n,
/// `source` is `system`, `user` or `agent`, only agent steps carry model, reasoning, call and
/// metric fields, every result names a call of its own step, and arguments are objects.
fn harbor_violations(atif: &serde_json::Value) -> Vec<String> {
    use serde_json::Value;
    fn keys(value: &Value, at: &str, allowed: &[&str], required: &[&str], out: &mut Vec<String>) {
        let Some(object) = value.as_object() else {
            out.push(format!("{at}: not an object"));
            return;
        };
        for key in object.keys() {
            if !allowed.contains(&key.as_str()) {
                out.push(format!("{at}.{key}: unexpected field"));
            }
        }
        for key in required {
            if !object.contains_key(*key) {
                out.push(format!("{at}.{key}: required field is missing"));
            }
        }
    }
    let mut out = Vec::new();
    keys(
        atif,
        "trajectory",
        &[
            "schema_version",
            "session_id",
            "trajectory_id",
            "agent",
            "steps",
            "notes",
            "final_metrics",
            "continued_trajectory_ref",
            "extra",
            "subagent_trajectories",
        ],
        &["agent", "steps"],
        &mut out,
    );
    let version = atif["schema_version"].as_str().unwrap_or("");
    if !(0..=8).any(|minor| version == format!("ATIF-v1.{minor}")) {
        out.push(format!("schema_version: got '{version}'"));
    }
    keys(
        &atif["agent"],
        "agent",
        &["name", "version", "model_name", "tool_definitions", "extra"],
        &["name", "version"],
        &mut out,
    );
    keys(
        &atif["final_metrics"],
        "final_metrics",
        &[
            "total_prompt_tokens",
            "total_completion_tokens",
            "total_cached_tokens",
            "total_cost_usd",
            "total_steps",
            "extra",
        ],
        &[],
        &mut out,
    );
    let steps = atif["steps"].as_array().cloned().unwrap_or_default();
    if steps.is_empty() {
        out.push("steps: at least one step".to_owned());
    }
    for (index, step) in steps.iter().enumerate() {
        let at = format!("steps[{index}]");
        keys(
            step,
            &at,
            &[
                "step_id",
                "timestamp",
                "source",
                "model_name",
                "reasoning_effort",
                "message",
                "reasoning_content",
                "tool_calls",
                "observation",
                "metrics",
                "is_copied_context",
                "llm_call_count",
                "extra",
            ],
            &["step_id", "source", "message"],
            &mut out,
        );
        if step["step_id"].as_u64() != Some(index as u64 + 1) {
            out.push(format!("{at}.step_id: expected {}", index + 1));
        }
        let source = step["source"].as_str().unwrap_or("");
        if !["system", "user", "agent"].contains(&source) {
            out.push(format!("{at}.source: got '{source}'"));
        }
        if !step["message"].is_string() {
            out.push(format!("{at}.message: expected a string"));
        }
        if source != "agent" {
            for field in [
                "model_name",
                "reasoning_effort",
                "reasoning_content",
                "tool_calls",
                "metrics",
            ] {
                if step.get(field).is_some() {
                    out.push(format!("{at}.{field}: only agent steps may have it"));
                }
            }
        }
        if let Some(timestamp) = step["timestamp"].as_str() {
            // `datetime.fromisoformat` after replacing `Z`: date, `T`, time.
            let shape = timestamp.len() >= 19
                && timestamp.as_bytes()[4] == b'-'
                && timestamp.as_bytes()[10] == b'T'
                && timestamp.as_bytes()[13] == b':';
            if !shape {
                out.push(format!("{at}.timestamp: invalid ISO 8601 '{timestamp}'"));
            }
        }
        if !step["metrics"].is_null() {
            keys(
                &step["metrics"],
                &format!("{at}.metrics"),
                &[
                    "prompt_tokens",
                    "completion_tokens",
                    "cached_tokens",
                    "cost_usd",
                    "prompt_token_ids",
                    "completion_token_ids",
                    "logprobs",
                    "extra",
                ],
                &[],
                &mut out,
            );
        }
        let mut ids = Vec::new();
        for (call_index, call) in step["tool_calls"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .enumerate()
        {
            let call_at = format!("{at}.tool_calls[{call_index}]");
            keys(
                call,
                &call_at,
                &["tool_call_id", "function_name", "arguments", "extra"],
                &["tool_call_id", "function_name", "arguments"],
                &mut out,
            );
            if !call["arguments"].is_object() {
                out.push(format!("{call_at}.arguments: expected an object"));
            }
            if let Some(id) = call["tool_call_id"].as_str() {
                ids.push(id.to_owned());
            }
        }
        if !step["observation"].is_null() {
            keys(
                &step["observation"],
                &format!("{at}.observation"),
                &["results"],
                &["results"],
                &mut out,
            );
            for (result_index, result) in step["observation"]["results"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .enumerate()
            {
                let result_at = format!("{at}.observation.results[{result_index}]");
                keys(
                    result,
                    &result_at,
                    &[
                        "source_call_id",
                        "content",
                        "subagent_trajectory_ref",
                        "extra",
                    ],
                    &[],
                    &mut out,
                );
                if let Some(id) = result["source_call_id"].as_str()
                    && !ids.iter().any(|known| known == id)
                {
                    out.push(format!(
                        "{result_at}: source_call_id '{id}' is not a call of step {}",
                        index + 1
                    ));
                }
            }
        }
    }
    out
}

#[test]
fn the_atif_export_passes_harbors_rules() {
    assert_eq!(
        harbor_violations(&serde_json::to_value(session().to_atif()).unwrap()),
        Vec::<String>::new()
    );

    // Every kind of step: estimated usage, a call before any reply text, a refused call with
    // arguments that are not an object, a stop by the repetition guard, and a run that ended
    // without an answer.
    let mut recorder = TrajectoryRecorder::new("session-2", agent());
    recorder.user_message("go");
    let mut malformed = call_event(
        "c1",
        "read_file",
        CallOutcome::InvalidArguments,
        "Error: bad",
    );
    if let TurnEvent::Call(report) = &mut malformed {
        report.call.arguments = json!("path=a.txt");
    }
    recorder.observe(&malformed);
    recorder.observe(&TurnEvent::Usage(UsageReport {
        call: TokenUsage {
            input: 0,
            output: 3,
            cached: 0,
        },
        turn: TokenUsage::default(),
        estimated: true,
    }));
    recorder.observe(&call_event(
        "c2",
        "list_dir",
        CallOutcome::RepeatLimit,
        "not run",
    ));
    recorder.observe(&TurnEvent::LoopStopped(
        "Stopped after repeated calls.".to_owned(),
    ));
    let atif = serde_json::to_value(recorder.finish(TrajectoryEnd::StepLimit).to_atif()).unwrap();
    assert_eq!(harbor_violations(&atif), Vec::<String>::new());
    let call = &atif["steps"][1]["tool_calls"][0];
    assert_eq!(call["arguments"], json!({}));
    assert_eq!(call["extra"]["raw_arguments"], "path=a.txt");
}

#[test]
fn the_ported_rules_catch_what_harbor_rejects() {
    let mut atif = serde_json::to_value(session().to_atif()).unwrap();
    atif["steps"][0]["metrics"] = json!({"completion_tokens": 1});
    atif["steps"][1]["step_id"] = json!(7);
    atif["steps"][1]["observation"]["results"][0]["source_call_id"] = json!("elsewhere");
    atif["agent"]["homepage"] = json!("x");
    let violations = harbor_violations(&atif);
    assert_eq!(violations.len(), 4, "{violations:#?}");
}

/// Checks a real export against the same rules:
/// `ATIF_FILE=run.atif.json cargo test -p sendril-agent --lib atif_file_from_the_environment -- --ignored`.
#[test]
#[ignore = "reads the file named by ATIF_FILE"]
fn atif_file_from_the_environment_passes_harbors_rules() {
    let path = std::env::var("ATIF_FILE").expect("set ATIF_FILE to an exported .atif.json");
    let text = std::fs::read_to_string(&path).expect("readable ATIF file");
    let atif: serde_json::Value = serde_json::from_str(&text).expect("ATIF is JSON");
    assert_eq!(harbor_violations(&atif), Vec::<String>::new(), "{path}");
}

#[test]
fn the_end_of_a_background_process_is_kept_as_the_model_was_told_it() {
    let mut recorder = TrajectoryRecorder::new("s", agent());
    recorder.observe(&TurnEvent::ProcessEnded {
        step: "Background process bg-1 (make) ended. Exit status 2.".to_owned(),
        notice: "Exit status 2.\nno rule".to_owned(),
    });
    let trajectory = recorder.finish(TrajectoryEnd::Cancelled);
    assert_eq!(
        trajectory.events[0].event,
        TrajectoryEvent::Note {
            source: "process".to_owned(),
            text: "Exit status 2.\nno rule".to_owned(),
        }
    );
}

#[test]
fn the_tools_of_a_turn_are_recorded_and_kept_out_of_the_atif_steps() {
    let mut recorder = TrajectoryRecorder::new("s", agent());
    recorder.user_message("Deploy");
    recorder.tools(
        vec!["exec".to_owned()],
        vec!["read_file".to_owned()],
        vec![WithheldTool {
            tool: "exec".to_owned(),
            source: "flags".to_owned(),
            reason: "give --allow-exec".to_owned(),
        }],
    );
    let trajectory = recorder.finish(TrajectoryEnd::Answer("No.".to_owned()));
    assert_eq!(trajectory.events[1].event.kind(), "tools");
    assert_eq!(
        Trajectory::from_jsonl(&trajectory.to_jsonl()).unwrap(),
        trajectory
    );
    let atif = trajectory.to_atif();
    assert_eq!(atif.steps.len(), 1);
    assert_eq!(atif.extra["tools"][0]["offered"], json!(["read_file"]));
    assert_eq!(atif.extra["tools"][0]["withheld"][0]["source"], "flags");
}

#[test]
fn two_parts_of_a_conversation_join_into_one_run() {
    let part = |text: &str| {
        let info = AgentInfo {
            name: "t".into(),
            version: "1".into(),
            model_name: Some(text.into()),
        };
        let mut recorder = TrajectoryRecorder::new(text, info);
        recorder.user_message(text);
        recorder.finish(TrajectoryEnd::Answer(text.into()))
    };
    let (mut first, mut second) = (part("one"), part("two"));
    (first.started_unix_ms, second.started_unix_ms) = (1000, 5000);
    (second.events[0].at_ms, second.wall_ms) = (7, 20);
    let joined = first.joined(second);
    assert_eq!(joined.events.len(), 3, "one end");
    assert_eq!(joined.end(), Some(&TrajectoryEnd::Answer("two".into())));
    assert_eq!((joined.events[1].at_ms, joined.wall_ms), (4007, 4020));
    assert_eq!(joined.session_id, "one");
}
