use super::*;

fn update(path: &str, hunks: &[(&str, &str)]) -> FilePatch {
    FilePatch::Update {
        path: path.into(),
        hunks: hunks
            .iter()
            .map(|(old, new)| Hunk {
                old: (*old).into(),
                new: (*new).into(),
            })
            .collect(),
    }
}

#[test]
fn the_envelope_format_updates_adds_and_deletes() {
    let patch = "*** Begin Patch\n*** Update File: src/a.rs\n@@ fn main\n keep\n-old\n+new\n+more\n@@\n tail\n-x\n+y\n*** Add File: docs/b.md\n+# Title\n+\n+text\n*** Delete File: gone.txt\n*** End Patch\n";
    assert_eq!(
        parse_patch(patch).unwrap(),
        vec![
            update(
                "src/a.rs",
                &[
                    ("keep\nold\n", "keep\nnew\nmore\n"),
                    ("tail\nx\n", "tail\ny\n")
                ]
            ),
            FilePatch::Add {
                path: "docs/b.md".into(),
                content: "# Title\n\ntext\n".into()
            },
            FilePatch::Delete {
                path: "gone.txt".into()
            },
        ]
    );
}

#[test]
fn a_blank_line_inside_a_hunk_is_a_blank_context_line() {
    let patch = "*** Begin Patch\n*** Update File: a\n one\n\n-two\n+2\n*** End Patch";
    assert_eq!(
        parse_patch(patch).unwrap(),
        vec![update("a", &[("one\n\ntwo\n", "one\n\n2\n")])]
    );
}

#[test]
fn a_unified_diff_of_two_files_with_git_headers() {
    let diff = "diff --git a/one.txt b/one.txt\nindex 1..2 100644\n--- a/one.txt\n+++ b/one.txt\n@@ -1,3 +1,3 @@\n a\n-b\n+B\n c\n--- a/two.txt\t2026-01-01\n+++ b/two.txt\n@@ -5 +5 @@\n-x\n+y\n\\ No newline at end of file\n";
    assert_eq!(
        parse_patch(diff).unwrap(),
        vec![
            update("one.txt", &[("a\nb\nc\n", "a\nB\nc\n")]),
            update("two.txt", &[("x\n", "y")]),
        ]
    );
}

#[test]
fn a_removed_line_that_looks_like_a_header_stays_content() {
    // "-- x" removed is written "--- x"; only "--- " followed by "+++ " opens a file.
    let diff = "--- a/f\n+++ b/f\n@@ -1,2 +1,1 @@\n--- x\n keep\n";
    assert_eq!(
        parse_patch(diff).unwrap(),
        vec![update("f", &[("-- x\nkeep\n", "keep\n")])]
    );
}

#[test]
fn dev_null_makes_a_unified_diff_create_or_delete() {
    let diff = "--- /dev/null\n+++ b/new.txt\n@@ -0,0 +1,2 @@\n+a\n+b\n--- a/old.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-a\n";
    assert_eq!(
        parse_patch(diff).unwrap(),
        vec![
            FilePatch::Add {
                path: "new.txt".into(),
                content: "a\nb\n".into()
            },
            FilePatch::Delete {
                path: "old.txt".into()
            },
        ]
    );
}

#[test]
fn bad_patches_say_where_and_why() {
    assert_eq!(parse_patch("  \n"), Err(PatchError::Empty));
    assert_eq!(
        parse_patch("*** Begin Patch\n*** End Patch"),
        Err(PatchError::Empty)
    );
    let error =
        parse_patch("*** Begin Patch\n*** Update File: a\nnonsense\n*** End Patch").unwrap_err();
    assert!(
        matches!(error, PatchError::Syntax { line: 3, .. }),
        "{error:?}"
    );
    let error = parse_patch("*** Begin Patch\n*** Add File: a\nplain\n*** End Patch").unwrap_err();
    assert!(error.to_string().contains("'+'"), "{error}");
    let error = parse_patch("*** Begin Patch\n*** Update File: a\n*** Move to: b\n*** End Patch")
        .unwrap_err();
    assert!(error.to_string().contains("moving"), "{error}");
    assert_eq!(
        parse_patch(&"x".repeat(MAX_PATCH_BYTES + 1)),
        Err(PatchError::TooLarge)
    );
}

#[test]
fn a_hunk_that_only_adds_has_no_anchor() {
    let hunks = [Hunk {
        old: String::new(),
        new: "added\n".into(),
    }];
    assert_eq!(
        edits_of("a.rs", &hunks),
        Err(PatchError::NoAnchor {
            path: "a.rs".into(),
            hunk: 1
        })
    );
}

use std::sync::Mutex;

use serde_json::json;

use crate::skills::SkillCatalogue;
use crate::tool::{AgentTool, ToolContext, Typed};

/// A host with two files; it applies edits to them the way `try_edits` does and keeps a log.
struct Files {
    files: Mutex<Vec<(String, String)>>,
    asked: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl crate::FileChanges for Files {
    async fn edit(&self, _: &ToolContext<'_>, request: EditRequest) -> ToolOutput {
        self.edit_many(
            &ToolContext::new(&SkillCatalogue::default()),
            &request.path.clone(),
            vec![request],
        )
        .await
    }

    async fn create(&self, _: &ToolContext<'_>, path: &str, content: &str) -> ToolOutput {
        let mut files = self.files.lock().unwrap();
        if files.iter().any(|(name, _)| name == path) {
            return ToolOutput::error(
                format!("Could not create {path}"),
                format!("{path} already exists."),
            );
        }
        files.push((path.to_owned(), content.to_owned()));
        self.asked.lock().unwrap().push(format!("create {path}"));
        ToolOutput::new(format!("Created {path}"), format!("Created {path}."))
    }

    async fn delete(&self, _: &ToolContext<'_>, path: &str) -> ToolOutput {
        let mut files = self.files.lock().unwrap();
        let Some(at) = files.iter().position(|(name, _)| name == path) else {
            return ToolOutput::error(
                format!("Could not delete {path}"),
                format!("{path} does not exist."),
            );
        };
        files.remove(at);
        self.asked.lock().unwrap().push(format!("delete {path}"));
        ToolOutput::new(format!("Deleted {path}"), format!("Deleted {path}."))
    }

    async fn edit_many(
        &self,
        _: &ToolContext<'_>,
        path: &str,
        edits: Vec<EditRequest>,
    ) -> ToolOutput {
        let mut files = self.files.lock().unwrap();
        let Some((_, content)) = files.iter_mut().find(|(name, _)| name == path) else {
            return ToolOutput::error(
                format!("Could not edit {path}"),
                format!("{path} cannot be read."),
            );
        };
        match crate::edit::try_edits(content, &edits) {
            Ok((after, _)) => {
                *content = after;
                self.asked.lock().unwrap().push(format!("edit {path}"));
                ToolOutput::new(format!("Edited {path}"), format!("Edited {path}."))
            }
            Err(error) => ToolOutput::error(format!("Could not edit {path}"), error),
        }
    }
}

async fn run_patch(files: &Files, patch: &str) -> ToolOutput {
    let skills = SkillCatalogue::default();
    let ctx = ToolContext {
        changes: Some(files),
        ..ToolContext::new(&skills)
    };
    match AgentTool::<()>::run(&Typed(ApplyPatch), &ctx, json!({ "patch": patch })).await {
        ToolOutcome::Output(output) => output,
        ToolOutcome::Interrupt(()) => panic!("apply_patch does not interrupt"),
    }
}

fn files() -> Files {
    Files {
        files: Mutex::new(vec![
            (
                "a.rs".into(),
                "fn a() {\n    one();\n    two();\n}\n".into(),
            ),
            ("b.rs".into(), "fn b() {}\n".into()),
        ]),
        asked: Mutex::default(),
    }
}

#[tokio::test]
async fn a_patch_changes_and_creates_files_through_the_host() {
    let host = files();
    let output = run_patch(
        &host,
        "*** Begin Patch\n*** Update File: a.rs\n fn a() {\n-    one();\n+    uno();\n     two();\n*** Add File: c.rs\n+fn c() {}\n*** End Patch",
    )
    .await;
    assert_eq!(output.kind, CallOutcome::Ok, "{}", output.text);
    assert!(output.text.contains("2 of 2"), "{}", output.text);
    let state = host.files.lock().unwrap().clone();
    assert_eq!(state[0].1, "fn a() {\n    uno();\n    two();\n}\n");
    assert_eq!(state[2], ("c.rs".to_owned(), "fn c() {}\n".to_owned()));
    assert_eq!(*host.asked.lock().unwrap(), ["edit a.rs", "create c.rs"]);
}

#[tokio::test]
async fn a_failing_file_is_reported_and_the_others_still_apply() {
    let host = files();
    let output = run_patch(
        &host,
        "--- a/a.rs\n+++ b/a.rs\n@@ -1 +1 @@\n-fn missing() {\n+fn x() {\n--- a/b.rs\n+++ b/b.rs\n@@ -1 +1 @@\n-fn b() {}\n+fn bee() {}\n",
    )
    .await;
    // One of two applied: not a failed call, but the text names the file that was not.
    assert_eq!(output.kind, CallOutcome::Ok);
    assert!(output.text.contains("1 of 2"), "{}", output.text);
    assert!(output.text.contains("a.rs: NOT applied"), "{}", output.text);
    assert!(output.text.contains("not found"), "{}", output.text);
    let state = host.files.lock().unwrap().clone();
    assert_eq!(
        state[0].1, "fn a() {\n    one();\n    two();\n}\n",
        "a failing file is untouched"
    );
    assert_eq!(state[1].1, "fn bee() {}\n");
}

#[tokio::test]
async fn a_failing_hunk_names_its_position_and_nothing_applies_when_every_file_fails() {
    let host = files();
    let output = run_patch(
        &host,
        "*** Begin Patch\n*** Update File: a.rs\n fn a() {\n-    one();\n+    uno();\n@@\n-    nine();\n+    nueve();\n*** End Patch",
    )
    .await;
    assert_eq!(output.kind, CallOutcome::Failed);
    assert!(output.text.starts_with("Error: "), "{}", output.text);
    assert!(output.text.contains("edit 2 of 2"), "{}", output.text);
    assert_eq!(
        host.files.lock().unwrap()[0].1,
        "fn a() {\n    one();\n    two();\n}\n"
    );
}

#[tokio::test]
async fn a_patch_deletes_files_through_the_host_beside_its_other_changes() {
    let host = files();
    let output = run_patch(
        &host,
        "*** Begin Patch\n*** Delete File: b.rs\n*** Update File: a.rs\n fn a() {\n-    one();\n+    uno();\n     two();\n*** End Patch",
    )
    .await;
    assert_eq!(output.kind, CallOutcome::Ok, "{}", output.text);
    assert!(output.text.contains("2 of 2"), "{}", output.text);
    assert_eq!(*host.asked.lock().unwrap(), ["delete b.rs", "edit a.rs"]);
    let state = host.files.lock().unwrap().clone();
    assert_eq!(state.len(), 1);
    assert_eq!(state[0].0, "a.rs");

    // The unified-diff form deletes too.
    let host = files();
    let output = run_patch(
        &host,
        "--- a/b.rs\n+++ /dev/null\n@@ -1 +0,0 @@\n-fn b() {}\n",
    )
    .await;
    assert_eq!(output.kind, CallOutcome::Ok, "{}", output.text);
    assert_eq!(*host.asked.lock().unwrap(), ["delete b.rs"]);
}

#[tokio::test]
async fn deleting_a_missing_file_fails_alone_and_a_host_without_deletion_refuses() {
    let host = files();
    let output = run_patch(
        &host,
        "*** Begin Patch\n*** Delete File: gone.rs\n*** Delete File: b.rs\n*** End Patch",
    )
    .await;
    assert_eq!(output.kind, CallOutcome::Ok);
    assert!(output.text.contains("1 of 2"), "{}", output.text);
    assert!(
        output.text.contains("gone.rs: NOT applied"),
        "{}",
        output.text
    );

    struct NoDelete;
    #[async_trait::async_trait]
    impl crate::FileChanges for NoDelete {
        async fn edit(&self, _: &ToolContext<'_>, _: EditRequest) -> ToolOutput {
            unreachable!()
        }
        async fn create(&self, _: &ToolContext<'_>, _: &str, _: &str) -> ToolOutput {
            unreachable!()
        }
    }
    let skills = SkillCatalogue::default();
    let ctx = ToolContext {
        changes: Some(&NoDelete),
        ..ToolContext::new(&skills)
    };
    let patch = "*** Begin Patch\n*** Delete File: b.rs\n*** End Patch";
    let ToolOutcome::Output(output) =
        AgentTool::<()>::run(&Typed(ApplyPatch), &ctx, json!({ "patch": patch })).await
    else {
        panic!("apply_patch does not interrupt");
    };
    assert_eq!(output.kind, CallOutcome::Failed);
    assert!(
        output.text.contains("not available here"),
        "{}",
        output.text
    );
}

#[test]
fn a_path_may_not_be_deleted_and_changed_in_the_same_patch() {
    for patch in [
        "*** Begin Patch\n*** Delete File: a.rs\n*** Add File: a.rs\n+x\n*** End Patch",
        "*** Begin Patch\n*** Update File: ./a.rs\n-x\n+y\n*** Delete File: a.rs\n*** End Patch",
    ] {
        let error = parse_patch(patch).unwrap_err();
        assert!(matches!(error, PatchError::Conflict { .. }), "{error}");
        assert!(error.to_string().contains("a.rs"));
    }
    // Two different files are fine.
    assert!(
        parse_patch("*** Begin Patch\n*** Delete File: a.rs\n*** Delete File: b.rs\n*** End Patch")
            .is_ok()
    );
}

#[tokio::test]
async fn secrets_anchorless_hunks_and_bad_patches_are_refused_and_secrets_are_not_deleted() {
    let host = files();
    let output = run_patch(
        &host,
        "*** Begin Patch\n*** Delete File: .env\n*** Update File: .env.local\n-A=1\n+A=2\n*** End Patch",
    )
    .await;
    assert_eq!(output.kind, CallOutcome::Failed);
    assert!(output.text.contains("may hold secrets"), "{}", output.text);
    assert!(
        !output.text.contains("deleting a file is not supported"),
        "{}",
        output.text
    );
    let output = run_patch(
        &host,
        "*** Begin Patch\n*** Update File: a.rs\n+only added\n*** End Patch",
    )
    .await;
    assert!(output.text.contains("cannot be placed"), "{}", output.text);
    let output = run_patch(&host, "nothing useful").await;
    assert!(
        output.text.starts_with("Error: the patch changes no file"),
        "{}",
        output.text
    );
    assert!(host.asked.lock().unwrap().is_empty());
}

#[test]
fn the_footprint_names_every_file_and_falls_back_to_anything() {
    let args = |patch: &str| ApplyPatchArgs {
        patch: patch.to_owned(),
    };
    let footprint = <ApplyPatch as TypedTool<()>>::footprint(
        &ApplyPatch,
        &args(
            "*** Begin Patch\n*** Update File: ./src/../a.rs\n-x\n+y\n*** Add File: b/c.rs\n+z\n*** End Patch",
        ),
    );
    assert_eq!(
        footprint.writes,
        Scope::Paths(vec!["a.rs".into(), "b/c.rs".into()])
    );
    // A path outside the folder, or a patch that does not parse, may touch anything.
    let outside = <ApplyPatch as TypedTool<()>>::footprint(
        &ApplyPatch,
        &args("*** Begin Patch\n*** Add File: ../x\n+z\n*** End Patch"),
    );
    assert_eq!(outside, Footprint::anything());
    assert_eq!(
        <ApplyPatch as TypedTool<()>>::footprint(&ApplyPatch, &args("")),
        Footprint::anything()
    );
}

#[test]
fn a_hunk_changes_the_last_line_of_a_file_without_a_final_newline() {
    use crate::edit::try_edits;
    let edited = |file: &str, patch: &str| {
        let patches = parse_patch(patch).unwrap();
        let FilePatch::Update { path, hunks } = &patches[0] else {
            panic!("{patches:?}");
        };
        try_edits(file, &edits_of(path, hunks).unwrap()).unwrap().0
    };
    let plain = "*** Begin Patch\n*** Update File: a\n@@\n one\n-two\n+2\n*** End Patch";
    assert_eq!(edited("one\ntwo", plain), "one\n2");
    assert_eq!(edited("one\r\ntwo", plain), "one\r\n2");
    // With git's own marks the final newline comes and goes as the patch says.
    let added = "--- a/a\n+++ b/a\n@@\n one\n-two\n\\ No newline at end of file\n+2\n";
    assert_eq!(edited("one\ntwo", added), "one\n2\n");
    let taken = "--- a/a\n+++ b/a\n@@\n one\n-two\n+2\n\\ No newline at end of file\n";
    assert_eq!(edited("one\ntwo\n", taken), "one\n2");
}

#[test]
fn a_rename_in_a_unified_diff_is_refused_not_ignored() {
    for patch in [
        "--- a/old\n+++ b/new\n@@\n-x\n+y\n",
        "diff --git a/old b/new\nsimilarity index 100%\nrename from old\nrename to new\n",
    ] {
        let error = parse_patch(patch).unwrap_err().to_string();
        assert!(error.contains("moving a file is not supported"), "{error}");
    }
}
