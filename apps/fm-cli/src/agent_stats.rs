//! `fm-cli agent-stats`: the ranked friction of the agent's tools (task 0408), read from the
//! app's own data (or `--config-dir`).

use std::fmt::Write as _;
use std::path::Path;

use fm_transport_dto::{AgentFrictionProbeKindDto, AgentFrictionReportDto};

/// The report from the app's data, or from `config_dir`.
pub(crate) fn stats(config_dir: Option<&Path>) -> AgentFrictionReportDto {
    crate::agent::open_service(config_dir).agent_friction_report()
}

/// The report as a table for the terminal: the first `top` tools, worst first, each with its
/// most common failure categories.
pub(crate) fn render(report: &AgentFrictionReportDto, top: usize) -> String {
    let mut text = format!(
        "Agent tool friction, last {} days: {} calls{}\n",
        report.window_days,
        report.total_calls,
        if report.collecting {
            ""
        } else {
            " (collection is off in Settings)"
        }
    );
    if report.tools.is_empty() && report.probes.is_empty() {
        text.push_str("No tool calls counted yet.\n");
        return text;
    }
    let _ = writeln!(
        text,
        "{:<24} {:>6} {:>7} {:>6} {:>6} {:>6} {:>6} {:>6}",
        "tool", "calls", "non-ok", "score", "repair", "repeat", "schema", "error"
    );
    for tool in report.tools.iter().take(top) {
        let _ = writeln!(
            text,
            "{:<24} {:>6} {:>6.0}% {:>6.2} {:>6} {:>6} {:>6} {:>6}",
            tool.tool,
            tool.calls,
            tool.non_ok_share * 100.0,
            tool.score,
            tool.repaired_alias + tool.repaired_json,
            tool.repeated,
            tool.schema_rejected,
            tool.tool_errors
        );
        if !tool.top_errors.is_empty() {
            let categories: Vec<String> = tool
                .top_errors
                .iter()
                .map(|error| format!("{} x{}", error.category, error.count))
                .collect();
            let _ = writeln!(text, "    errors: {}", categories.join(", "));
        }
    }
    if report.tools.len() > top {
        let _ = writeln!(text, "... and {} more", report.tools.len() - top);
    }
    if !report.turn_ends.is_empty() {
        let ends: Vec<String> = report
            .turn_ends
            .iter()
            .map(|end| format!("{} x{}", end.kind, end.count))
            .collect();
        let _ = writeln!(text, "Turn ends: {}", ends.join(", "));
    }
    if !report.probes.is_empty() {
        text.push_str("Names models reached for that no tool or argument has:\n");
        for probe in report.probes.iter().take(top) {
            let kind = match probe.kind {
                AgentFrictionProbeKindDto::UnknownTool => "tool",
                AgentFrictionProbeKindDto::ArgumentAlias => "argument",
            };
            let _ = writeln!(
                text,
                "    {kind} {} x{} ({})",
                probe.name, probe.count, probe.profile
            );
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use fm_transport_dto::{AgentFrictionCategoryDto, AgentToolFrictionDto, AgentTurnEndCountDto};

    use super::*;

    #[test]
    fn stats_with_no_data_say_so_and_with_data_list_the_worst_tool_first() {
        let data = tempfile::tempdir().unwrap();
        let empty = stats(Some(data.path()));
        assert!(empty.tools.is_empty());
        assert!(render(&empty, 5).contains("No tool calls counted yet."));

        let report = AgentFrictionReportDto {
            window_days: 30,
            collecting: false,
            total_calls: 12,
            tools: vec![AgentToolFrictionDto {
                tool: "edit_file".into(),
                calls: 12,
                ok: 6,
                repaired_alias: 1,
                repaired_json: 0,
                schema_rejected: 2,
                tool_errors: 4,
                policy_denied: 0,
                person_denied: 0,
                repeated: 3,
                non_ok_share: 0.5,
                score: 1.25,
                top_errors: vec![AgentFrictionCategoryDto {
                    category: "edit_no_match".into(),
                    count: 4,
                }],
                profiles: Vec::new(),
            }],
            turn_ends: vec![AgentTurnEndCountDto {
                kind: "answer".into(),
                count: 2,
            }],
            probes: vec![fm_transport_dto::AgentFrictionProbeDto {
                profile: "qwen".into(),
                kind: AgentFrictionProbeKindDto::UnknownTool,
                name: "replace".into(),
                count: 3,
            }],
        };
        let text = render(&report, 5);
        assert!(text.contains("tool replace x3 (qwen)"), "{text}");
        assert!(text.contains("collection is off"), "{text}");
        assert!(text.contains("edit_file"), "{text}");
        assert!(text.contains("50%"), "{text}");
        assert!(text.contains("edit_no_match x4"), "{text}");
        assert!(text.contains("answer x2"), "{text}");
        assert!(render(&report, 0).contains("... and 1 more"));
    }
}
