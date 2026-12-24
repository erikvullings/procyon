use sendril_agent::{Repair, TurnSignal};

use super::*;

fn ok(tool: &str) -> TurnSignal {
    TurnSignal::Ok { tool: tool.into() }
}

fn rejected(tool: &str, category: &'static str) -> TurnSignal {
    TurnSignal::SchemaRejected {
        tool: tool.into(),
        category,
    }
}

fn failed(tool: &str, category: &'static str) -> TurnSignal {
    TurnSignal::ToolError {
        tool: tool.into(),
        category,
    }
}

fn end(kind: &'static str) -> TurnSignal {
    TurnSignal::TurnEnd { kind }
}

fn stats() -> (tempfile::TempDir, FrictionStats) {
    let directory = tempfile::tempdir().unwrap();
    let stats = FrictionStats::in_directory(directory.path());
    (directory, stats)
}

fn row<'a>(report: &'a AgentFrictionReportDto, tool: &str) -> &'a AgentToolFrictionDto {
    report
        .tools
        .iter()
        .find(|row| row.tool == tool)
        .unwrap_or_else(|| panic!("no row for {tool}: {report:?}"))
}

#[test]
fn a_turns_signals_are_counted_per_tool_and_survive_a_restart() {
    let (directory, stats) = stats();
    stats.record_turn_on(
        100,
        "model-a",
        &[
            TurnSignal::Repaired {
                tool: "read_file".into(),
                kind: Repair::Alias,
            },
            ok("read_file"),
            TurnSignal::Repaired {
                tool: "grep".into(),
                kind: Repair::Json,
            },
            TurnSignal::RepeatedCall {
                tool: "grep".into(),
            },
            rejected("grep", "field_names"),
            failed("grep", "not_found"),
            end("answer"),
        ],
    );
    let restarted = FrictionStats::in_directory(directory.path());
    let report = restarted.report_on(100, true);
    let grep = row(&report, "grep");
    assert_eq!(
        (grep.calls, grep.ok, grep.schema_rejected, grep.tool_errors),
        (2, 0, 1, 1)
    );
    assert_eq!(
        (grep.repaired_json, grep.repaired_alias, grep.repeated),
        (1, 0, 1)
    );
    let read = row(&report, "read_file");
    assert_eq!((read.calls, read.ok, read.repaired_alias), (1, 1, 1));
    assert_eq!(report.total_calls, 3);
    assert_eq!(report.turn_ends.len(), 1);
    assert_eq!(report.turn_ends[0].kind, "answer");
    assert!(report.collecting);
}

#[test]
fn the_window_rolls_and_forgets_old_days() {
    let (_directory, stats) = stats();
    stats.record_turn_on(1, "m", &[ok("old"), end("answer")]);
    stats.record_turn_on(1 + WINDOW_DAYS - 1, "m", &[ok("edge")]);
    // The last day of the window still counts the first day...
    let report = stats.report_on(WINDOW_DAYS, true);
    assert_eq!(report.tools.len(), 2, "{report:?}");
    // ...the next day does not, in the report or in the file after the next turn.
    let report = stats.report_on(WINDOW_DAYS + 1, true);
    assert_eq!(report.tools.len(), 1);
    assert_eq!(report.tools[0].tool, "edge");
    assert!(report.turn_ends.is_empty());
    stats.record_turn_on(WINDOW_DAYS + 1, "m", &[ok("new")]);
    let stored: Store =
        serde_json::from_str(&std::fs::read_to_string(&stats.path).unwrap()).unwrap();
    assert!(!stored.days.contains_key(&1));
    assert_eq!(stored.version, VERSION);
}

#[test]
fn tools_are_ranked_by_friction_with_repeats_and_repairs_weighted() {
    let (_directory, stats) = stats();
    let mut signals = Vec::new();
    // Always fine.
    signals.extend((0..10).map(|_| ok("list_dir")));
    // Half of the calls fail: score 0.5.
    signals.extend((0..5).flat_map(|_| [ok("edit_file"), failed("edit_file", "no_match")]));
    // Never fails, but repeats and needs repairs: friction still.
    for _ in 0..4 {
        signals.push(TurnSignal::Repaired {
            tool: "grep".into(),
            kind: Repair::Alias,
        });
        signals.push(TurnSignal::RepeatedCall {
            tool: "grep".into(),
        });
        signals.push(ok("grep"));
    }
    // Refused by the person: counts, lightly.
    signals.extend([
        TurnSignal::PersonDenied {
            tool: "exec".into(),
        },
        TurnSignal::PolicyDenied {
            tool: "exec".into(),
        },
    ]);
    stats.record_turn_on(5, "m", &signals);
    let report = stats.report_on(5, true);
    let order: Vec<&str> = report.tools.iter().map(|row| row.tool.as_str()).collect();
    // grep never fails, yet its repairs and repeats outweigh edit_file's one failure in two.
    assert_eq!(order, ["grep", "edit_file", "exec", "list_dir"]);
    let edit = row(&report, "edit_file");
    assert!((edit.non_ok_share - 0.5).abs() < 1e-9);
    assert!((edit.score - 0.5).abs() < 1e-9);
    let grep = row(&report, "grep");
    assert_eq!(grep.non_ok_share, 0.0);
    assert!((grep.score - 2.0).abs() < 1e-9, "{}", grep.score);
    let exec = row(&report, "exec");
    assert_eq!((exec.calls, exec.ok), (2, 0));
    assert!((exec.non_ok_share - 1.0).abs() < 1e-9);
    assert!((exec.score - 0.25).abs() < 1e-9);
    assert_eq!(row(&report, "list_dir").score, 0.0);
}

#[test]
fn ties_in_the_ranking_break_by_calls_then_name() {
    let (_directory, stats) = stats();
    stats.record_turn_on(
        5,
        "m",
        &[
            failed("b", "x"),
            failed("a", "x"),
            failed("c", "x"),
            ok("c"),
            ok("c"),
            failed("d", "x"),
            failed("d", "x"),
        ],
    );
    let report = stats.report_on(5, true);
    let order: Vec<&str> = report.tools.iter().map(|row| row.tool.as_str()).collect();
    assert_eq!(order, ["d", "a", "b", "c"]);
}

#[test]
fn a_tool_lists_its_top_error_categories_and_its_profiles() {
    let (_directory, stats) = stats();
    let mut a = vec![failed("edit_file", "no_match"); 3];
    a.push(failed("edit_file", "stale"));
    a.push(rejected("edit_file", "field_names"));
    a.push(ok("edit_file"));
    stats.record_turn_on(5, "weak", &a);
    stats.record_turn_on(6, "strong", &[ok("edit_file"), ok("edit_file")]);
    let report = stats.report_on(6, true);
    let edit = row(&report, "edit_file");
    let categories: Vec<(&str, u32)> = edit
        .top_errors
        .iter()
        .map(|error| (error.category.as_str(), error.count))
        .collect();
    assert_eq!(
        categories,
        [("no_match", 3), ("field_names", 1), ("stale", 1)]
    );
    let profiles: Vec<(&str, u32)> = edit
        .profiles
        .iter()
        .map(|profile| (profile.profile.as_str(), profile.calls))
        .collect();
    assert_eq!(profiles, [("weak", 6), ("strong", 2)]);
    assert!(edit.profiles[0].score > edit.profiles[1].score);
}

#[test]
fn what_is_stored_is_names_and_counts_only() {
    let (_directory, stats) = stats();
    stats.record_turn_on(
        5,
        "model-a",
        &[failed("edit_file", "no_match"), end("answer")],
    );
    let text = std::fs::read_to_string(&stats.path).unwrap();
    for word in ["edit_file", "no_match", "model-a", "answer"] {
        assert!(text.contains(word), "{text}");
    }
    assert!(text.contains("\"version\":1"), "{text}");
}

#[test]
fn a_damaged_or_old_file_is_replaced_and_a_newer_one_is_left_alone() {
    let (_directory, stats) = stats();
    std::fs::write(&stats.path, "not json").unwrap();
    stats.record_turn_on(5, "m", &[ok("a")]);
    assert_eq!(stats.report_on(5, true).tools.len(), 1);

    std::fs::write(&stats.path, r#"{"version":0,"days":{}}"#).unwrap();
    stats.record_turn_on(5, "m", &[ok("b")]);
    let report = stats.report_on(5, true);
    assert_eq!(report.tools.len(), 1);
    assert_eq!(report.tools[0].tool, "b");

    let newer = r#"{"version":99,"days":{}}"#;
    std::fs::write(&stats.path, newer).unwrap();
    stats.record_turn_on(5, "m", &[ok("c")]);
    assert_eq!(std::fs::read_to_string(&stats.path).unwrap(), newer);
}

#[test]
fn no_signals_write_nothing_and_a_missing_file_reports_nothing() {
    let (_directory, stats) = stats();
    assert!(stats.report_on(5, false).tools.is_empty());
    assert!(!stats.report_on(5, false).collecting);
    stats.record_turn_on(5, "m", &[]);
    assert!(!stats.path.exists());
}

#[test]
fn names_past_the_caps_are_counted_together() {
    let (_directory, stats) = stats();
    let signals: Vec<TurnSignal> = (0..MAX_TOOLS + 5)
        .map(|n| ok(&format!("tool-{n}")))
        .collect();
    stats.record_turn_on(5, &"p".repeat(500), &signals);
    let report = stats.report_on(5, true);
    assert_eq!(report.tools.len(), MAX_TOOLS + 1);
    assert_eq!(row(&report, OVERFLOW).calls, 5);
    assert_eq!(
        row(&report, "tool-0").profiles[0].profile.chars().count(),
        MAX_NAME_CHARS
    );
    let blank = FrictionStats::in_directory(tempfile::tempdir().unwrap().keep());
    blank.record_turn_on(5, "  ", &[ok("a")]);
    assert_eq!(
        blank.report_on(5, true).tools[0].profiles[0].profile,
        UNKNOWN_PROFILE
    );
}

#[test]
fn two_writers_on_one_folder_lose_no_turn() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().to_path_buf();
    // Each handle stands for a process: its own in-process mutex, the same files.
    let threads: Vec<_> = (0..4)
        .map(|_| {
            let path = path.clone();
            std::thread::spawn(move || {
                let stats = FrictionStats::in_directory(path);
                for _ in 0..25 {
                    stats.record_turn_on(100, "m", &[ok("read_file")]);
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    let report = FrictionStats::in_directory(&path).report_on(100, true);
    assert_eq!(row(&report, "read_file").calls, 100);
}

#[test]
fn nudges_and_whether_calls_followed_are_counted_with_the_turn_ends() {
    let (_directory, stats) = stats();
    stats.record_turn_on(
        100,
        "model-a",
        &[
            TurnSignal::Nudged { kind: "phrase" },
            TurnSignal::NudgeFollowed { kind: "phrase" },
            TurnSignal::Nudged { kind: "phrase" },
            end("answer"),
        ],
    );
    let report = stats.report_on(100, true);
    let count = |kind: &str| {
        report
            .turn_ends
            .iter()
            .find(|end| end.kind == kind)
            .map(|end| end.count)
    };
    assert_eq!(count("nudge:phrase"), Some(2));
    assert_eq!(count("nudge_followed:phrase"), Some(1));
    // A nudge is not a call of any tool.
    assert!(report.tools.is_empty());
}

#[test]
fn made_up_names_and_aliases_are_counted_per_model() {
    let (_directory, stats) = stats();
    let unknown = TurnSignal::UnknownName {
        name: "replace".into(),
    };
    stats.record_turn_on(
        100,
        "qwen",
        &[
            unknown.clone(),
            unknown,
            TurnSignal::ArgumentAlias {
                tool: "read_file".into(),
                written: "file_path".into(),
            },
        ],
    );
    let report = stats.report_on(100, true);
    let probes: Vec<_> = report
        .probes
        .iter()
        .map(|probe| (probe.profile.as_str(), probe.name.as_str(), probe.count))
        .collect();
    assert_eq!(
        probes,
        [("qwen", "replace", 2), ("qwen", "read_file.file_path", 1)]
    );
    assert!(report.tools.is_empty());
}
