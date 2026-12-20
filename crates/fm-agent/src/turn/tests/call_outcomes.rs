//! Every finished call is reported with a typed outcome (task 0412).

use super::*;
use crate::edit::EditMatch;
use crate::{CallOutcome, CallReport};

fn reports(run: &Run) -> Vec<&CallReport> {
    run.events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::Call(report) => Some(report),
            _ => None,
        })
        .collect()
}

fn outcomes(run: &Run) -> Vec<CallOutcome> {
    reports(run).iter().map(|report| report.outcome).collect()
}

#[tokio::test]
async fn an_unknown_tool_bad_arguments_and_a_good_call_are_told_apart() {
    let mut host = ScriptedModel::new(&[
        r#"TOOL {"id":"a","name":"shut","arguments":{}}"#,
        r#"TOOL {"id":"b","name":"shout","arguments":{"wrod":"hi"}}"#,
        r#"TOOL {"id":"c","name":"shout","arguments":{"word":"hi"}}"#,
        "Done.",
    ]);
    let run = turn(&mut host).await;
    assert_eq!(
        outcomes(&run),
        [
            CallOutcome::UnknownTool,
            CallOutcome::InvalidArguments,
            CallOutcome::Ok
        ]
    );
    let good = reports(&run)[2];
    assert_eq!(good.call.id, "c");
    assert_eq!(good.call.name, "shout");
    assert_eq!(good.result, "HI");
    assert_eq!(good.result_bytes, 2);
    assert!(good.duration > Duration::ZERO);
}

#[tokio::test]
async fn the_repetition_guard_and_the_calls_it_skips_are_reported() {
    let mut host = ScriptedModel::new(&[
        r#"TOOL {"tool":"shout","word":"hi","suffix":"!"}"#,
        r#"TOOL {"tool":"shout","suffix":"!","text":"hi"}"#,
        concat!(
            r#"TOOL {"tool":"shout","word":"hi","suffix":"!"}"#,
            "\n",
            r#"TOOL {"tool":"shout","suffix":"!","text":"hi"}"#,
            "\n",
            r#"TOOL {"tool":"shout","word":"another"}"#
        ),
    ]);
    let run = turn(&mut host).await;
    assert_eq!(
        outcomes(&run),
        [
            CallOutcome::Ok,
            CallOutcome::Ok,
            CallOutcome::Ok,
            CallOutcome::RepeatLimit,
            CallOutcome::Skipped
        ]
    );
}

#[tokio::test]
async fn an_interrupting_call_and_the_calls_after_it_are_reported() {
    let mut host = ScriptedModel::new(&[
        "TOOL {\"tool\":\"ask\",\"word\":\"ok?\"}\nTOOL {\"tool\":\"shout\",\"word\":\"b\"}",
    ]);
    let run = turn(&mut host).await;
    assert_eq!(
        outcomes(&run),
        [CallOutcome::Interrupted, CallOutcome::Skipped]
    );
    assert_eq!(reports(&run)[0].result, "");
}

#[tokio::test]
async fn a_policy_refusal_is_denied() {
    let mut registry = crate::ToolRegistry::<Approval>::new();
    registry.register(Typed(crate::edit::EditFile));
    let skills = SkillCatalogue::default();
    let edits = ApprovedEdits::default();
    let ctx = ToolContext {
        changes: Some(&edits),
        ..ToolContext::new(&skills)
    };
    let options = TurnOptions {
        policy: Some(crate::Policy::with_mode(crate::PermissionMode::Plan)),
        ..TurnOptions::default()
    };
    let mut host = ScriptedModel::new(&[EDIT_A, "Done."]);
    let mut seen = Vec::new();
    run_turn(&mut host, &registry, &ctx, &options, &mut |event| {
        if let TurnEvent::Call(report) = event {
            seen.push(report.outcome);
        }
    })
    .await
    .unwrap();
    assert_eq!(seen, [CallOutcome::Denied]);
}

#[tokio::test]
async fn a_person_who_says_no_declines() {
    let gate = FixedGate(false, AtomicUsize::new(0));
    let mut registry = crate::ToolRegistry::<Approval>::new();
    registry.register(Typed(Look));
    let skills = SkillCatalogue::default();
    let ctx = ToolContext {
        permission_gate: Some(&gate),
        ..ToolContext::new(&skills)
    };
    let options = TurnOptions {
        policy: Some(crate::Policy {
            mode: crate::PermissionMode::Auto,
            rules: vec![crate::PermissionRule {
                tool: "look".to_owned(),
                pattern: Some("notes/*".to_owned()),
                permission: crate::Permission::Ask,
            }],
            ..Default::default()
        }),
        ..TurnOptions::default()
    };
    let mut host = ScriptedModel::new(&[r#"TOOL {"tool":"look","path":"notes/plan.md"}"#, "Done."]);
    let mut seen = Vec::new();
    run_turn(&mut host, &registry, &ctx, &options, &mut |event| {
        if let TurnEvent::Call(report) = event {
            seen.push(report.outcome);
        }
    })
    .await
    .unwrap();
    assert_eq!(seen, [CallOutcome::Declined]);
}

#[tokio::test]
async fn a_footprint_outside_the_sandbox_is_denied() {
    let (run, _, _) = footprint_turn(&call("save", "../escape.md")).await;
    assert_eq!(outcomes(&run), [CallOutcome::Denied]);
}

/// A host that applies edits at the indentation tier.
struct IndentedEdits;

#[async_trait]
impl crate::FileChanges for IndentedEdits {
    async fn edit(&self, _: &ToolContext<'_>, _: crate::edit::EditRequest) -> ToolOutput {
        ToolOutput::new("Edited", "Edited.").with_edit_tier(EditMatch::Indentation)
    }

    async fn create(&self, _: &ToolContext<'_>, name: &str, _: &str) -> ToolOutput {
        ToolOutput::new("Created", name)
    }
}

#[tokio::test]
async fn the_tier_an_edit_matched_at_reaches_the_host() {
    let mut registry = crate::ToolRegistry::<Approval>::new();
    registry.register(Typed(crate::edit::EditFile));
    let skills = SkillCatalogue::default();
    let ctx = ToolContext {
        changes: Some(&IndentedEdits),
        ..ToolContext::new(&skills)
    };
    let mut host = ScriptedModel::new(&[EDIT_A, "Done."]);
    let mut seen = Vec::new();
    run_turn(
        &mut host,
        &registry,
        &ctx,
        &TurnOptions::default(),
        &mut |event| {
            if let TurnEvent::Call(report) = event {
                seen.push((report.outcome, report.edit_tier));
            }
        },
    )
    .await
    .unwrap();
    assert_eq!(seen, [(CallOutcome::Ok, Some(EditMatch::Indentation))]);
}
