use super::*;

fn facts<'a>(tool: &'a str, class: ToolClass, subjects: &'a [String]) -> CallFacts<'a> {
    CallFacts {
        tool,
        class,
        effect: match class {
            ToolClass::Read => ToolEffect::ReadOnly,
            _ => ToolEffect::Exclusive,
        },
        subjects,
    }
}

fn rule(tool: &str, pattern: Option<&str>, permission: Permission) -> PermissionRule {
    PermissionRule {
        tool: tool.to_owned(),
        pattern: pattern.map(str::to_owned),
        permission,
    }
}

#[test]
fn globs_match_runs_single_characters_and_literals() {
    assert!(glob_matches("*", ""));
    assert!(glob_matches("*.env", "config/.env"));
    assert!(glob_matches("src/*", "src/a/b.rs"));
    assert!(glob_matches("git status*", "git status --short"));
    assert!(glob_matches("a?c", "abc"));
    assert!(glob_matches("github__*", "github__create_issue"));
    assert!(!glob_matches("*.env", "config/.env.example"));
    assert!(!glob_matches("src/*", "lib/src/a.rs"));
    assert!(!glob_matches("a?c", "ac"));
    assert!(glob_matches("*a*b*", "xxaxxbxx"));
}

#[test]
fn each_mode_has_its_defaults() {
    let none: [String; 0] = [];
    let verdict = |mode, class| Policy::with_mode(mode).decide(facts("t", class, &none));
    use PermissionMode::*;
    use ToolClass::*;
    for mode in [Plan, Ask, AcceptEdits, Auto] {
        assert_eq!(verdict(mode, Read), Verdict::Allow);
    }
    assert!(matches!(verdict(Plan, Edit), Verdict::Deny(_)));
    assert!(matches!(verdict(Plan, Execute), Verdict::Deny(_)));
    assert!(matches!(verdict(Plan, External), Verdict::Deny(_)));
    assert_eq!(verdict(Ask, Edit), Verdict::Ask);
    assert_eq!(verdict(Ask, Execute), Verdict::Ask);
    assert_eq!(verdict(AcceptEdits, Edit), Verdict::Allow);
    assert_eq!(verdict(AcceptEdits, Execute), Verdict::Ask);
    assert_eq!(verdict(Auto, Edit), Verdict::Allow);
    assert_eq!(verdict(Auto, Execute), Verdict::Allow);
    // Code the person did not write always asks.
    assert_eq!(verdict(Auto, External), Verdict::Ask);
}

#[test]
fn plan_mode_lets_read_only_outside_tools_ask() {
    let none: [String; 0] = [];
    let call = CallFacts {
        effect: ToolEffect::ReadOnly,
        ..facts("github__search", ToolClass::External, &none)
    };
    assert_eq!(
        Policy::with_mode(PermissionMode::Plan).decide(call),
        Verdict::Ask
    );
}

#[test]
fn deny_wins_over_ask_and_ask_over_allow() {
    let env = ["app/.env".to_owned()];
    let readme = ["README.md".to_owned()];
    let policy = Policy {
        mode: PermissionMode::Auto,
        rules: vec![
            rule("*", None, Permission::Allow),
            rule("edit_file", Some("*.md"), Permission::Ask),
            rule("*_file", Some("*.env"), Permission::Deny),
        ],
    };
    let Verdict::Deny(reason) = policy.decide(facts("edit_file", ToolClass::Edit, &env)) else {
        panic!("expected a refusal");
    };
    assert!(reason.contains("*.env"), "{reason}");
    assert_eq!(
        policy.decide(facts("edit_file", ToolClass::Edit, &readme)),
        Verdict::Ask
    );
    assert_eq!(
        policy.decide(facts("read_file", ToolClass::Read, &env)),
        Verdict::Deny(
            "the person's permission settings do not allow this (rule for *_file on *.env)"
                .to_owned()
        )
    );
}

#[test]
fn an_allow_rule_overrides_the_mode() {
    let command = ["git status".to_owned()];
    let policy = Policy {
        mode: PermissionMode::Ask,
        rules: vec![rule("run_command", Some("git status*"), Permission::Allow)],
    };
    assert_eq!(
        policy.decide(facts("run_command", ToolClass::Execute, &command)),
        Verdict::Allow
    );
    let other = ["rm -rf x".to_owned()];
    assert_eq!(
        policy.decide(facts("run_command", ToolClass::Execute, &other)),
        Verdict::Ask
    );
}

#[test]
fn a_subject_pattern_never_matches_a_call_without_subjects() {
    let none: [String; 0] = [];
    let policy = Policy {
        mode: PermissionMode::Ask,
        rules: vec![rule("*", Some("*"), Permission::Deny)],
    };
    assert_eq!(
        policy.decide(facts("read_skill", ToolClass::Read, &none)),
        Verdict::Allow
    );
}

#[test]
fn policies_round_trip_through_json() {
    let policy = Policy {
        mode: PermissionMode::AcceptEdits,
        rules: vec![rule("web_fetch", None, Permission::Deny)],
    };
    let json = serde_json::to_value(&policy).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "mode": "accept_edits",
            "rules": [{"tool": "web_fetch", "permission": "deny"}]
        })
    );
    assert_eq!(serde_json::from_value::<Policy>(json).unwrap(), policy);
}
