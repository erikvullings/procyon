use std::sync::Mutex;

use super::*;

#[derive(Default)]
struct Sink(Mutex<Vec<PermissionRule>>);

impl RuleSink for Sink {
    fn accept(&self, rule: &PermissionRule) -> bool {
        self.0.lock().unwrap().push(rule.clone());
        true
    }
}

fn subjects(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

fn rule(tool: &str, pattern: Option<&str>, permission: Permission) -> PermissionRule {
    PermissionRule {
        tool: tool.to_owned(),
        pattern: pattern.map(str::to_owned),
        permission,
    }
}

/// One request's learning over `store`, with the rules already in force.
fn learning<'a>(
    store: &'a LearnedRules,
    sink: &'a Sink,
    threshold: u32,
    rules: Vec<PermissionRule>,
) -> Learning<'a> {
    Learning::new(
        LearningTooling {
            store,
            sink,
            threshold,
        },
        rules,
        site(),
    )
}

/// Where the commands of these tests run: a working folder and a home, as text (the classifier
/// does no file access).
fn site() -> CommandSite {
    CommandSite {
        cwd: Some("/work/app".to_owned()),
        home: Some("/home/me".to_owned()),
    }
}

fn approve_n(learning: &Learning<'_>, tool: &str, subjects: &[String], times: usize) {
    for _ in 0..times {
        let call = Call { tool, subjects };
        assert!(learning.proposal(call).is_none());
        learning.approved(call, None, Accept::Once);
    }
}

#[test]
fn the_proposal_appears_with_the_approval_after_the_threshold_and_not_before() {
    let dir = tempfile::tempdir().unwrap();
    let store = LearnedRules::in_directory(dir.path());
    let sink = Sink::default();
    let learning = learning(&store, &sink, 3, Vec::new());
    let status = subjects(&["git status --short"]);
    approve_n(&learning, "exec", &status, 3);
    // A different flag set is the same candidate, so the fourth approval carries the rule.
    let proposal = learning
        .proposal(Call {
            tool: "exec",
            subjects: &subjects(&["git status"]),
        })
        .expect("proposal");
    assert_eq!(
        proposal.rule,
        rule("exec", Some("git status*"), Permission::Allow)
    );
    // A call the candidate does not cover has none.
    assert!(
        learning
            .proposal(Call {
                tool: "exec",
                subjects: &subjects(&["cargo test"]),
            })
            .is_none()
    );
}

#[test]
fn a_denial_of_a_covered_call_resets_the_count_but_an_unrelated_one_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let store = LearnedRules::in_directory(dir.path());
    let sink = Sink::default();
    let learning = learning(&store, &sink, 3, Vec::new());
    let status = subjects(&["git status"]);
    approve_n(&learning, "exec", &status, 2);
    learning.declined(Call {
        tool: "exec",
        subjects: &subjects(&["cargo build"]),
    });
    approve_n(&learning, "exec", &status, 1);
    assert!(
        learning
            .proposal(Call {
                tool: "exec",
                subjects: &status,
            })
            .is_some()
    );
    learning.declined(Call {
        tool: "exec",
        subjects: &subjects(&["git status -s"]),
    });
    assert!(
        learning
            .proposal(Call {
                tool: "exec",
                subjects: &status,
            })
            .is_none()
    );
    approve_n(&learning, "exec", &status, 3);
}

/// Task 0429: whatever the host, a command the classifier refuses is not counted into a proposal,
/// not offered, and not accepted, even when an answer names a rule for it.
#[test]
fn a_command_that_deletes_or_writes_outside_the_workspace_is_never_offered_or_accepted() {
    let dir = tempfile::tempdir().unwrap();
    let store = LearnedRules::in_directory(dir.path());
    let sink = Sink::default();
    let learning = learning(&store, &sink, 1, Vec::new());
    for (command, pattern) in [
        ("rm -rf build", "rm*"),
        ("find . -name x -delete", "find*"),
        ("git clean -fd", "git clean*"),
        ("cp a.txt /etc/a.txt", "cp*"),
        ("cp a.txt ../b.txt", "cp*"),
        ("curl -o f https://x.test", "curl*"),
        ("sudo git status", "sudo*"),
    ] {
        let call_subjects = subjects(&[command]);
        let call = Call {
            tool: "exec",
            subjects: &call_subjects,
        };
        approve_n(&learning, "exec", &call_subjects, 3);
        assert!(learning.proposal(call).is_none(), "{command}");
        let forged = RuleProposal {
            rule: rule("exec", Some(pattern), Permission::Allow),
        };
        learning.approved(call, Some(&forged), Accept::Always);
        assert!(!learning.accepted_covers(call), "{command}");
    }
    assert!(sink.0.lock().unwrap().is_empty());
}

#[test]
fn counts_survive_a_new_request_and_a_new_process() {
    let dir = tempfile::tempdir().unwrap();
    let sink = Sink::default();
    let status = subjects(&["git status"]);
    {
        let store = LearnedRules::in_directory(dir.path());
        approve_n(&learning(&store, &sink, 3, Vec::new()), "exec", &status, 2);
    }
    let store = LearnedRules::in_directory(dir.path());
    let learning = learning(&store, &sink, 3, Vec::new());
    approve_n(&learning, "exec", &status, 1);
    assert!(
        learning
            .proposal(Call {
                tool: "exec",
                subjects: &status
            })
            .is_some()
    );
}

#[test]
fn a_candidate_that_could_cover_something_denied_or_asked_is_never_offered() {
    let dir = tempfile::tempdir().unwrap();
    let store = LearnedRules::in_directory(dir.path());
    let sink = Sink::default();
    let status = subjects(&["git status"]);
    for restricting in [
        rule("exec", Some("git status --porcelain*"), Permission::Deny),
        rule("exec", Some("git*"), Permission::Ask),
    ] {
        let learning = learning(&store, &sink, 1, vec![restricting]);
        // Counted elsewhere, so the count is high enough.
        store.approved(&rule_key(
            &generalize_call("exec", &status, &site()).unwrap(),
        ));
        assert!(
            learning
                .proposal(Call {
                    tool: "exec",
                    subjects: &status
                })
                .is_none()
        );
    }
}

#[test]
fn a_rule_already_allowed_a_suppressed_one_and_a_zero_threshold_are_not_offered() {
    let dir = tempfile::tempdir().unwrap();
    let store = LearnedRules::in_directory(dir.path());
    let sink = Sink::default();
    let status = subjects(&["git status"]);
    let key = rule_key(&generalize_call("exec", &status, &site()).unwrap());
    store.approved(&key);
    let call = Call {
        tool: "exec",
        subjects: &status,
    };
    assert!(
        learning(&store, &sink, 1, Vec::new())
            .proposal(call)
            .is_some()
    );
    let allowed = vec![rule("exec", Some("git status*"), Permission::Allow)];
    assert!(learning(&store, &sink, 1, allowed).proposal(call).is_none());
    assert!(
        learning(&store, &sink, 0, Vec::new())
            .proposal(call)
            .is_none()
    );
    store.suppress(&key);
    assert!(store.is_suppressed(&key));
    assert!(
        learning(&store, &sink, 1, Vec::new())
            .proposal(call)
            .is_none()
    );
}

#[test]
fn accepting_writes_through_the_sink_and_covers_the_rest_of_the_request() {
    let dir = tempfile::tempdir().unwrap();
    let store = LearnedRules::in_directory(dir.path());
    let sink = Sink::default();
    let learning = learning(&store, &sink, 2, Vec::new());
    let status = subjects(&["git status"]);
    approve_n(&learning, "exec", &status, 2);
    let call = Call {
        tool: "exec",
        subjects: &status,
    };
    let offered = learning.proposal(call).unwrap();
    assert!(!learning.accepted_covers(call));
    learning.approved(call, Some(&offered), Accept::Always);
    assert_eq!(
        *sink.0.lock().unwrap(),
        [rule("exec", Some("git status*"), Permission::Allow)]
    );
    assert!(learning.accepted_covers(Call {
        tool: "exec",
        subjects: &subjects(&["git status -s"])
    }));
    assert!(!learning.accepted_covers(Call {
        tool: "exec",
        subjects: &subjects(&["git push"])
    }));
    // The count starts over once the rule exists.
    assert_eq!(store.count(&rule_key(&offered.rule)), 0);
}

#[test]
fn dont_suggest_stores_a_suppression_and_adds_no_rule() {
    let dir = tempfile::tempdir().unwrap();
    let store = LearnedRules::in_directory(dir.path());
    let sink = Sink::default();
    let learning = learning(&store, &sink, 1, Vec::new());
    let status = subjects(&["git status"]);
    approve_n(&learning, "exec", &status, 1);
    let call = Call {
        tool: "exec",
        subjects: &status,
    };
    let offered = learning.proposal(call).unwrap();
    learning.suppress(&offered);
    assert!(sink.0.lock().unwrap().is_empty());
    assert!(learning.proposal(call).is_none());
}

#[test]
fn an_accepted_rule_must_be_the_one_offered_for_the_call() {
    let dir = tempfile::tempdir().unwrap();
    let store = LearnedRules::in_directory(dir.path());
    let sink = Sink::default();
    let learning = learning(&store, &sink, 1, Vec::new());
    let call_subjects = subjects(&["rm -rf build"]);
    let call = Call {
        tool: "exec",
        subjects: &call_subjects,
    };
    // A forged or stale proposal for a command the generalisation refuses adds no rule.
    let forged = RuleProposal {
        rule: rule("exec", Some("rm*"), Permission::Allow),
    };
    learning.approved(call, Some(&forged), Accept::Always);
    // Nor does "always" without any offer.
    learning.approved(call, None, Accept::Always);
    assert!(sink.0.lock().unwrap().is_empty());
    assert!(!learning.accepted_covers(call));
    // A suppressed rule can no longer be accepted either.
    let status = subjects(&["git status"]);
    approve_n(&learning, "exec", &status, 1);
    let status_call = Call {
        tool: "exec",
        subjects: &status,
    };
    let offered = learning.proposal(status_call).unwrap();
    learning.suppress(&offered);
    learning.approved(status_call, Some(&offered), Accept::Always);
    assert!(sink.0.lock().unwrap().is_empty());
}

#[test]
fn a_new_suppression_or_count_never_fails_on_an_unwritable_folder() {
    let dir = tempfile::tempdir().unwrap();
    let blocked = dir.path().join("file");
    std::fs::write(&blocked, "x").unwrap();
    let store = LearnedRules::in_directory(&blocked.join("inside"));
    assert_eq!(store.approved("k"), 0);
    store.suppress("k");
    assert!(!store.is_suppressed("k"));
}
