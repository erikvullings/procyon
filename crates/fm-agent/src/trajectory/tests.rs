use std::time::Duration;

use serde_json::json;

use super::*;
use crate::{
    CallOutcome, CallReport, EditMatch, TokenUsage, ToolCallRecord, TurnEvent, UsageReport,
};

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
