//! Verifies the real workspace against the layering rules in §3 and §4 of the
//! coding-agent specification.

use std::path::{Path, PathBuf};
use std::process::Command;

use fm_test_support::architecture::{check, load_workspace_graph};

/// Native libraries that only the separately packaged semantic worker ships.
const WORKER_ONLY_NATIVE_CRATES: [&str; 6] = [
    "zvec-rust",
    "zvec-rust-sys",
    "ort",
    "ort-sys",
    "lattice-inference",
    "pdfium-render",
];

#[test]
fn desktop_gemma_opt_in_does_not_link_worker_only_native_libraries() {
    // A desktop bundle does not carry the worker's dynamic libraries, so
    // linking them into the host makes the released app fail at launch.
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for features in ["", "semantic-gemma"] {
        let output = Command::new(
            std::env::var_os("CARGO").map_or_else(|| PathBuf::from("cargo"), PathBuf::from),
        )
        .current_dir(&workspace)
        .args([
            "tree",
            "-p",
            "fm-desktop",
            "--target",
            "all",
            "-e",
            "normal",
            "--prefix",
            "none",
            "--format",
            "{p}",
        ])
        .args(if features.is_empty() {
            Vec::new()
        } else {
            vec!["--features", features]
        })
        .output()
        .expect("failed to run `cargo tree`");
        assert!(
            output.status.success(),
            "`cargo tree` failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let tree = String::from_utf8_lossy(&output.stdout);
        let linked: Vec<&str> = tree
            .lines()
            .filter_map(|line| line.split_whitespace().next())
            .filter(|name| WORKER_ONLY_NATIVE_CRATES.contains(name))
            .collect();
        assert!(
            linked.is_empty(),
            "fm-desktop with features {features:?} links worker-only native crates: {linked:?}"
        );
    }
}

#[test]
fn workspace_crates_respect_the_documented_layering() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let graph = load_workspace_graph(manifest_dir);

    let violations = check(&graph);

    assert!(
        violations.is_empty(),
        "workspace architecture violations:\n{}",
        violations
            .iter()
            .map(|violation| format!("  - {violation}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// Workspace crates `fm-knowledge` may depend on (task 0378). It stays below `fm-application`:
/// no host and no application service. Language-model access goes through the `KnowledgeLlm` trait, which
/// the application implements; `sendril-llm` is allowed only for its provider-neutral request and error types.
const FM_KNOWLEDGE_ALLOWED_DEPENDENCIES: [&str; 15] = [
    "fm-domain",
    "fm-events",
    "sendril-llm",
    "fm-platform",
    "fm-semantic-components",
    "fm-semantic-conversion",
    "fm-semantic-docling",
    "fm-semantic-library",
    "fm-semantic-protocol",
    "fm-semantic-worker",
    "fm-settings",
    "fm-transport-dto",
    "fm-vcs-status",
    "fm-vfs",
    "fm-vfs-local",
];

#[test]
fn fm_knowledge_depends_only_on_the_semantic_and_contract_crates() {
    let graph = load_workspace_graph(Path::new(env!("CARGO_MANIFEST_DIR")));
    let knowledge = graph
        .crates
        .iter()
        .find(|node| node.name == "fm-knowledge")
        .expect("fm-knowledge is a workspace member");
    let workspace: Vec<&str> = graph.crates.iter().map(|node| node.name.as_str()).collect();
    let unexpected: Vec<&String> = knowledge
        .dependencies
        .iter()
        .filter(|dependency| workspace.contains(&dependency.as_str()))
        .filter(|dependency| !FM_KNOWLEDGE_ALLOWED_DEPENDENCIES.contains(&dependency.as_str()))
        .collect();
    assert!(
        unexpected.is_empty(),
        "fm-knowledge may not depend on {unexpected:?}"
    );
}
