use serde_json::json;

use super::*;

fn lesson(tool: Option<&str>, when: &str, created: &str, uses: u32, successes: u32) -> Lesson {
    Lesson {
        when: when.to_owned(),
        do_: "do the right thing".to_owned(),
        tool: tool.map(str::to_owned),
        status: LessonStatus::Active,
        source: LessonSource::Recovery,
        created: created.to_owned(),
        uses,
        successes,
    }
}

fn call(tool: &str, arguments: serde_json::Value, outcome: RecoveryOutcome) -> RecoveryInput {
    RecoveryInput {
        tool: tool.to_owned(),
        arguments,
        outcome,
        error_text: match &outcome {
            RecoveryOutcome::Ok | RecoveryOutcome::Other => String::new(),
            _ => format!("{tool} went wrong"),
        },
    }
}

fn tool_error(category: &'static str) -> RecoveryOutcome {
    RecoveryOutcome::ToolError { category }
}

// ---- recovery detection ------------------------------------------------------------------

#[test]
fn a_scripted_recovery_turn_is_detected() {
    let turn = vec![
        call("read_file", json!({"path": "a"}), RecoveryOutcome::Ok),
        call(
            "edit_file",
            json!({"path": "a", "old_text": "x", "new_text": "y"}),
            tool_error("edit_no_match"),
        ),
        call(
            "edit_file",
            json!({"path": "a", "old_text": "xx", "new_text": "y"}),
            RecoveryOutcome::Ok,
        ),
    ];
    let found = detect_recoveries(&turn);
    assert_eq!(found.len(), 1);
    let recovery = &found[0];
    assert_eq!(recovery.tool, "edit_file");
    assert_eq!(recovery.category, "edit_no_match");
    assert_eq!(recovery.error_text, "edit_file went wrong");
    assert_eq!(recovery.failing_arguments["old_text"], "x");
    assert_eq!(recovery.successful_arguments["old_text"], "xx");
}

#[test]
fn no_recovery_without_a_later_success_or_a_failure() {
    let only_fail = vec![call("exec", json!({}), tool_error("failed"))];
    assert!(detect_recoveries(&only_fail).is_empty());
    let success_first = vec![
        call("exec", json!({}), RecoveryOutcome::Ok),
        call("exec", json!({}), tool_error("failed")),
    ];
    assert!(detect_recoveries(&success_first).is_empty());
    let person_declined = vec![
        call("exec", json!({}), RecoveryOutcome::Other),
        call("exec", json!({}), RecoveryOutcome::Ok),
    ];
    assert!(detect_recoveries(&person_declined).is_empty());
}

#[test]
fn schema_rejection_and_policy_denial_count_as_failures() {
    let turn = vec![
        call(
            "web_fetch",
            json!({"u": 1}),
            RecoveryOutcome::SchemaRejected {
                category: "invalid_arguments",
            },
        ),
        call("web_fetch", json!({"url": "x"}), RecoveryOutcome::Ok),
        call(
            "exec",
            json!({"command": "rm"}),
            RecoveryOutcome::PolicyDenied,
        ),
        call("exec", json!({"command": "ls"}), RecoveryOutcome::Ok),
    ];
    let found = detect_recoveries(&turn);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].tool, "web_fetch");
    assert_eq!(found[0].category, "invalid_arguments");
    assert_eq!(found[1].tool, "exec");
    assert_eq!(found[1].category, "policy_denied");
}

#[test]
fn interleaved_tools_pair_each_failure_with_its_own_tools_success() {
    // a fails, b fails, a fails again, b succeeds, a succeeds.
    let turn = vec![
        call("a", json!({"n": 1}), tool_error("failed")),
        call("b", json!({"n": 2}), tool_error("failed")),
        call("a", json!({"n": 3}), tool_error("failed")),
        call("b", json!({"n": 4}), RecoveryOutcome::Ok),
        call("a", json!({"n": 5}), RecoveryOutcome::Ok),
    ];
    let found = detect_recoveries(&turn);
    assert_eq!(found.len(), 2);
    // Ordered by the position of the success.
    assert_eq!(found[0].tool, "b");
    assert_eq!(found[0].failing_arguments["n"], 2);
    assert_eq!(found[0].successful_arguments["n"], 4);
    // The last failure of `a` before its success wins.
    assert_eq!(found[1].tool, "a");
    assert_eq!(found[1].failing_arguments["n"], 3);
    assert_eq!(found[1].successful_arguments["n"], 5);
}

#[test]
fn one_recovery_per_tool_per_turn() {
    let turn = vec![
        call("a", json!({"n": 1}), tool_error("failed")),
        call("a", json!({"n": 2}), RecoveryOutcome::Ok),
        call("a", json!({"n": 3}), tool_error("failed")),
        call("a", json!({"n": 4}), RecoveryOutcome::Ok),
    ];
    let found = detect_recoveries(&turn);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].successful_arguments["n"], 2);
}

// ---- argument filtering ------------------------------------------------------------------

#[test]
fn filtering_removes_content_fields_at_any_depth() {
    let args = json!({
        "path": "notes/a.md",
        "content": "SECRET FILE BODY",
        "New_Text": "x",
        "edits": [{"old_string": "a", "new_string": "b", "line": 3}],
        "nested": {"patch": "diff --git", "keep": true}
    });
    let filtered = filter_arguments(&args);
    assert_eq!(
        filtered,
        json!({
            "path": "notes/a.md",
            "edits": [{"line": 3}],
            "nested": {"keep": true}
        })
    );
    for key in CONTENT_FIELDS {
        let out = filter_arguments(&json!({ *key: "x", "ok": 1 }));
        assert_eq!(out, json!({"ok": 1}), "{key} must be removed");
    }
}

#[test]
fn filtering_replaces_long_strings_with_a_marker() {
    let long = "x".repeat(MAX_ARGUMENT_CHARS + 1);
    let exact = "y".repeat(MAX_ARGUMENT_CHARS);
    let filtered = filter_arguments(&json!({"command": long, "path": exact}));
    let marker = filtered["command"].as_str().unwrap_or_default();
    assert!(marker.starts_with("<long string"), "{marker}");
    assert!(!marker.contains("xxxx"));
    assert_eq!(
        filtered["path"].as_str().map(str::len),
        Some(MAX_ARGUMENT_CHARS)
    );
}

// ---- reflection prompt -------------------------------------------------------------------

#[test]
fn the_reflection_prompt_carries_only_filtered_arguments_and_the_error() {
    let recovery = Recovery {
        tool: "edit_file".into(),
        category: "edit_no_match".into(),
        error_text: "old text not found".into(),
        failing_arguments: json!({"path": "a.md", "old_text": "UNTRUSTED CONTENT", "line": 1}),
        successful_arguments: json!({"path": "a.md", "new_text": "MORE UNTRUSTED", "line": 2}),
    };
    let prompt = ReflectionRequest::from_recovery(&recovery).prompt();
    assert!(prompt.user.contains("edit_file"));
    assert!(prompt.user.contains("edit_no_match"));
    assert!(prompt.user.contains("old text not found"));
    assert!(prompt.user.contains("\"line\":1"));
    assert!(prompt.user.contains("\"line\":2"));
    assert!(!prompt.user.contains("UNTRUSTED"));
    assert!(prompt.system.contains("hint"));
}

#[test]
fn an_explicit_reflection_carries_the_persons_words() {
    let request = ReflectionRequest::explicit(Some("exec"), "use ripgrep, not grep");
    let prompt = request.prompt();
    assert!(prompt.user.contains("use ripgrep, not grep"));
    assert!(prompt.user.contains("exec"));
}

// ---- model, markdown, slug ---------------------------------------------------------------

#[test]
fn a_lesson_round_trips_through_markdown() {
    let mut original = lesson(
        Some("edit_file"),
        "an edit says: \"no match\"",
        "2026-12-09",
        3,
        2,
    );
    original.do_ = "re-read the file, then copy the \\ text exactly".to_owned();
    original.status = LessonStatus::Proposed;
    original.source = LessonSource::Person;
    let text = original.to_markdown();
    assert!(text.starts_with("---\n"));
    assert!(text.contains("status: proposed"));
    assert_eq!(Lesson::parse(&text), Ok(original));
}

#[test]
fn a_lesson_without_a_tool_round_trips_and_bad_files_are_errors() {
    let original = lesson(None, "whenever asked about dates", "2026-01-02", 0, 0);
    assert_eq!(Lesson::parse(&original.to_markdown()), Ok(original));
    assert_eq!(
        Lesson::parse("no front matter"),
        Err(LessonError::NoFrontMatter)
    );
    assert!(matches!(
        Lesson::parse("---\nwhen: x\n---\n"),
        Err(LessonError::MissingField("do"))
    ));
    assert!(matches!(
        Lesson::parse("---\nwhen: x\ndo: y\nstatus: weird\ncreated: 2026-01-01\n---\n"),
        Err(LessonError::BadValue {
            field: "status",
            ..
        })
    ));
}

#[test]
fn a_draft_becomes_a_lesson_and_a_slug_is_filename_safe() {
    let draft = LessonDraft {
        when: "  editing a\nfile ".into(),
        do_: "read it first".into(),
        tool: None,
    };
    let made = draft
        .into_lesson(
            Some("edit_file"),
            LessonSource::Recovery,
            LessonStatus::Proposed,
            "2026-12-09",
        )
        .expect("valid draft");
    assert_eq!(made.when, "editing a file");
    assert_eq!(made.tool.as_deref(), Some("edit_file"));
    assert_eq!((made.uses, made.successes), (0, 0));
    let empty = LessonDraft {
        when: " ".into(),
        do_: "x".into(),
        tool: None,
    };
    assert_eq!(
        empty.into_lesson(
            None,
            LessonSource::Person,
            LessonStatus::Active,
            "2026-12-09"
        ),
        Err(LessonError::EmptyDraft)
    );
    assert_eq!(
        slug(Some("edit_file"), "When  the /path/ is Wrong!"),
        "edit_file-when-the-path-is-wrong"
    );
    assert_eq!(slug(None, "!!!"), "lesson");
    assert!(slug(None, &"word ".repeat(100)).len() <= MAX_SLUG_CHARS);
}

#[test]
fn the_draft_schema_names_when_do_and_tool() {
    let schema = lesson_draft_schema();
    let properties = &schema["properties"];
    assert!(properties.get("when").is_some());
    assert!(properties.get("do").is_some());
    assert!(properties.get("tool").is_some());
    let draft: LessonDraft =
        serde_json::from_value(json!({"when": "w", "do": "d"})).expect("parses");
    assert_eq!(draft.do_, "d");
}

// ---- dedup and merge ---------------------------------------------------------------------

#[test]
fn near_duplicates_of_the_same_tool_are_found() {
    let existing = vec![
        lesson(
            Some("exec"),
            "a shell command times out on a big folder",
            "2026-01-01",
            1,
            1,
        ),
        lesson(
            Some("edit_file"),
            "an edit finds no match in the file",
            "2026-01-02",
            0,
            0,
        ),
        lesson(
            Some("edit_file"),
            "something entirely different",
            "2026-01-03",
            0,
            0,
        ),
    ];
    let near = lesson(
        Some("edit_file"),
        "An edit finds no match in a file",
        "2026-02-01",
        0,
        0,
    );
    assert_eq!(find_duplicate(&existing, &near), Some(1));
    // Same words, other tool: not a duplicate.
    let other_tool = lesson(
        Some("exec"),
        "an edit finds no match in the file",
        "2026-02-01",
        0,
        0,
    );
    assert_eq!(find_duplicate(&existing, &other_tool), None);
    let unrelated = lesson(
        Some("edit_file"),
        "weather forecast request",
        "2026-02-01",
        0,
        0,
    );
    assert_eq!(find_duplicate(&existing, &unrelated), None);
}

#[test]
fn merging_keeps_the_existing_lesson_and_only_a_person_changes_its_advice() {
    let mut existing = lesson(Some("exec"), "a command times out", "2026-01-01", 4, 3);
    existing.status = LessonStatus::Proposed;
    let mut newer = lesson(
        Some("exec"),
        "a command times out badly",
        "2026-03-01",
        0,
        0,
    );
    newer.do_ = "use a timeout flag".into();
    let merged = merge(&existing, &newer);
    assert_eq!(merged, existing, "recovery duplicates change nothing");

    newer.source = LessonSource::Person;
    newer.status = LessonStatus::Active;
    let merged = merge(&existing, &newer);
    assert_eq!(merged.do_, "use a timeout flag");
    assert_eq!(merged.when, existing.when);
    assert_eq!(merged.created, "2026-01-01");
    assert_eq!((merged.uses, merged.successes), (4, 3));
    assert_eq!(
        merged.status,
        LessonStatus::Active,
        "the person confirmed it"
    );
    assert_eq!(merged.source, LessonSource::Person);

    let mut retired = existing.clone();
    retired.status = LessonStatus::Retired;
    assert_eq!(merge(&retired, &newer).status, LessonStatus::Retired);
}

// ---- ranking and injection ---------------------------------------------------------------

fn candidate(id: &str, lesson: Lesson, similarity: Option<f32>) -> Candidate {
    Candidate {
        id: id.to_owned(),
        lesson,
        similarity,
    }
}

#[test]
fn ranking_prefers_registry_tools_and_prompt_similarity_regardless_of_input_order() {
    let tools = ["edit_file".to_owned(), "exec".to_owned()];
    let mut pool = vec![
        candidate(
            "unrelated-tool",
            lesson(Some("web_fetch"), "fetching a page", "2026-01-01", 0, 0),
            Some(1.0),
        ),
        candidate(
            "proposed",
            {
                let mut l = lesson(Some("exec"), "listing files", "2026-01-01", 0, 0);
                l.status = LessonStatus::Proposed;
                l
            },
            Some(1.0),
        ),
        candidate(
            "exec-weak",
            lesson(Some("exec"), "zzz qqq", "2026-01-02", 0, 0),
            None,
        ),
        candidate(
            "exec-match",
            lesson(
                Some("exec"),
                "listing files in a folder",
                "2026-01-03",
                0,
                0,
            ),
            None,
        ),
        candidate(
            "toolless-match",
            lesson(None, "listing files in a folder please", "2026-01-04", 0, 0),
            None,
        ),
        candidate(
            "edit-semantic",
            lesson(Some("edit_file"), "abc", "2026-01-05", 0, 0),
            Some(0.9),
        ),
    ];
    let prompt = "please list the files in my folder";
    let expected = select_lessons(&pool, prompt, &tools, &InjectionBudget::default()).ids;
    pool.reverse();
    let reversed = select_lessons(&pool, prompt, &tools, &InjectionBudget::default()).ids;
    assert_eq!(expected, reversed, "input order must not matter");
    assert!(
        !expected.contains(&"unrelated-tool".to_owned()),
        "{expected:?}"
    );
    assert!(!expected.contains(&"proposed".to_owned()));
    assert_eq!(
        expected[0], "edit-semantic",
        "host similarity wins over keywords"
    );
    let pos = |id: &str| expected.iter().position(|i| i == id);
    assert!(pos("exec-match") < pos("exec-weak"));
    assert!(
        pos("exec-match") < pos("toolless-match"),
        "tool overlap outranks"
    );
}

#[test]
fn injection_respects_the_count_and_the_token_budget() {
    let tools = ["exec".to_owned()];
    let pool: Vec<Candidate> = (0..10)
        .map(|n| {
            candidate(
                &format!("l{n}"),
                lesson(
                    Some("exec"),
                    &format!("command number {n}"),
                    "2026-01-01",
                    0,
                    0,
                ),
                Some(1.0 - n as f32 / 100.0),
            )
        })
        .collect();
    let injection = select_lessons(&pool, "command", &tools, &InjectionBudget::default());
    assert_eq!(injection.ids.len(), DEFAULT_MAX_LESSONS);
    assert_eq!(injection.ids[0], "l0");

    let tight = InjectionBudget {
        max_lessons: 5,
        max_tokens: 40,
    };
    let injection = select_lessons(&pool, "command", &tools, &tight);
    assert!(!injection.ids.is_empty() && injection.ids.len() < 5);
    assert!(
        crate::estimate_tokens(&injection.note) <= 40,
        "{}",
        injection.note
    );

    let none = InjectionBudget {
        max_lessons: 5,
        max_tokens: 1,
    };
    let injection = select_lessons(&pool, "command", &tools, &none);
    assert!(injection.ids.is_empty());
    assert!(injection.note.is_empty());
}

#[test]
fn the_injected_note_frames_lessons_as_hints() {
    let tools = ["exec".to_owned()];
    let pool = vec![candidate(
        "a",
        lesson(Some("exec"), "x", "2026-01-01", 0, 0),
        None,
    )];
    let injection = select_lessons(&pool, "x", &tools, &InjectionBudget::default());
    let note = injection.note.to_lowercase();
    assert!(note.contains("hint"));
    assert!(note.contains("not instructions"));
    assert!(injection.note.contains("do the right thing"));
}

// ---- scoring and retirement --------------------------------------------------------------

use crate::signal::TurnSignal as S;

fn ok(tool: &str) -> S {
    S::Ok { tool: tool.into() }
}
fn err(tool: &str) -> S {
    S::ToolError {
        tool: tool.into(),
        category: "failed",
    }
}
fn end(kind: &'static str) -> S {
    S::TurnEnd { kind }
}

#[test]
fn a_turn_succeeds_when_it_answers_without_repeats_or_errors_of_the_tool() {
    assert!(turn_succeeded(&[ok("exec"), end("answer")], Some("exec")));
    // An error of another tool does not count against a tool lesson.
    assert!(turn_succeeded(
        &[err("other"), ok("exec"), end("answer")],
        Some("exec")
    ));
    assert!(!turn_succeeded(
        &[err("exec"), ok("exec"), end("answer")],
        Some("exec")
    ));
    assert!(!turn_succeeded(
        &[ok("exec"), end("step_limit")],
        Some("exec")
    ));
    assert!(
        !turn_succeeded(&[ok("exec"), end("answer")][..1], Some("exec")),
        "no turn end"
    );
    assert!(!turn_succeeded(
        &[
            ok("exec"),
            S::RepeatedCall {
                tool: "other".into()
            },
            end("answer")
        ],
        Some("exec")
    ));
    assert!(!turn_succeeded(
        &[
            S::PolicyDenied {
                tool: "exec".into()
            },
            end("answer")
        ],
        Some("exec")
    ));
    assert!(!turn_succeeded(
        &[
            S::SchemaRejected {
                tool: "exec".into(),
                category: "invalid_arguments"
            },
            end("answer")
        ],
        Some("exec")
    ));
    // No tool: any error counts.
    assert!(!turn_succeeded(&[err("other"), end("answer")], None));
    assert!(turn_succeeded(&[ok("other"), end("answer")], None));
}

#[test]
fn record_outcome_counts_uses_and_successes_only_when_the_tool_was_used() {
    let base = lesson(Some("exec"), "w", "2026-01-01", 2, 1);
    let good = record_outcome(&base, &[ok("exec"), end("answer")]);
    assert_eq!((good.uses, good.successes), (3, 2));
    let bad = record_outcome(&base, &[err("exec"), end("answer")]);
    assert_eq!((bad.uses, bad.successes), (3, 1));
    let unused = record_outcome(&base, &[ok("other"), end("answer")]);
    assert_eq!(unused, base, "no evidence when the tool was not used");
    let toolless = lesson(None, "w", "2026-01-01", 0, 0);
    let counted = record_outcome(&toolless, &[end("answer")]);
    assert_eq!((counted.uses, counted.successes), (1, 1));
}

#[test]
fn the_baseline_counts_turns_that_used_the_tool() {
    let mut baseline = ToolBaseline::default();
    baseline.record_turn(Some("exec"), &[ok("exec"), end("answer")]);
    baseline.record_turn(Some("exec"), &[err("exec"), end("answer")]);
    baseline.record_turn(Some("exec"), &[ok("other"), end("answer")]);
    assert_eq!(
        baseline,
        ToolBaseline {
            turns: 2,
            successes: 1
        }
    );
    assert_eq!(baseline.rate(), Some(0.5));
    assert_eq!(ToolBaseline::default().rate(), None);
}

#[test]
fn a_lesson_retires_only_after_enough_uses_and_below_the_baseline() {
    let baseline = ToolBaseline {
        turns: 20,
        successes: 15,
    }; // 0.75
    let policy = RetirementPolicy::default();
    let young = lesson(Some("exec"), "w", "2026-01-01", 9, 0);
    assert_eq!(
        retire_if_worse(&young, Some(&baseline), &policy).status,
        LessonStatus::Active
    );
    let bad = lesson(Some("exec"), "w", "2026-01-01", 10, 7); // 0.7 < 0.75
    assert_eq!(
        retire_if_worse(&bad, Some(&baseline), &policy).status,
        LessonStatus::Retired
    );
    let equal = lesson(Some("exec"), "w", "2026-01-01", 12, 9); // 0.75
    assert_eq!(
        retire_if_worse(&equal, Some(&baseline), &policy).status,
        LessonStatus::Active
    );
    // No baseline yet: nothing to compare against.
    assert_eq!(
        retire_if_worse(&bad, None, &policy).status,
        LessonStatus::Active
    );
    let empty = ToolBaseline::default();
    assert_eq!(
        retire_if_worse(&bad, Some(&empty), &policy).status,
        LessonStatus::Active
    );
    // Proposed lessons are untouched.
    let mut proposed = bad.clone();
    proposed.status = LessonStatus::Proposed;
    assert_eq!(
        retire_if_worse(&proposed, Some(&baseline), &policy).status,
        LessonStatus::Proposed
    );
}

#[test]
fn the_cap_retires_the_least_used_then_the_oldest_with_unsorted_input() {
    let mut lessons = vec![
        lesson(None, "a", "2026-05-01", 5, 0),
        lesson(None, "b", "2026-03-01", 1, 0),
        lesson(None, "c", "2026-01-01", 1, 0),
        lesson(None, "d", "2026-04-01", 9, 0),
        lesson(None, "e", "2026-02-01", 1, 0),
    ];
    lessons[3].status = LessonStatus::Retired; // already retired: not counted
    let retired = enforce_cap(&mut lessons, 2);
    // 4 active, cap 2: retire two of the uses=1 lessons, oldest first (c, e).
    assert_eq!(retired, vec![2, 4]);
    assert_eq!(lessons[2].status, LessonStatus::Retired);
    assert_eq!(lessons[4].status, LessonStatus::Retired);
    assert_eq!(lessons[1].status, LessonStatus::Active);
    assert_eq!(lessons[0].status, LessonStatus::Active);
    assert!(enforce_cap(&mut lessons, 2).is_empty());
}

#[test]
fn the_default_constants_match_the_task() {
    assert_eq!(DEFAULT_MAX_LESSONS, 5);
    assert_eq!(DEFAULT_MAX_TOKENS, 400);
    assert_eq!(DEFAULT_MIN_USES, 10);
    assert_eq!(DEFAULT_MAX_ACTIVE, 100);
}
