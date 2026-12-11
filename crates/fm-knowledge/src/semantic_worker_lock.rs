//! The part of `Cargo.lock` that builds the semantic worker, for the release candidate
//! fingerprint. It mirrors `semanticWorkerLockClosure` in `scripts/check-desktop-gemma-release.mjs`,
//! the rule the desktop gate and `resign-gemma-candidate.mjs` use, so an unrelated lock change
//! (a new desktop-only dependency, a release version bump) cannot make the evaluation and the
//! gate disagree about whether the worker changed.

use std::collections::{BTreeMap, BTreeSet};

const WORKER_CRATE: &str = "fm-semantic-worker";

#[derive(Debug)]
struct LockPackage {
    name: String,
    version: String,
    source: Option<String>,
    checksum: Option<String>,
    dependencies: Vec<String>,
}

/// Canonical text of every locked package the worker can reach, one line per package in
/// lock-file identity order. Workspace members are identified by name alone: their own version is
/// a release number, not a worker build input.
#[must_use]
pub fn worker_lock_closure(lock: &str) -> String {
    let packages = parse_lock(lock);
    let workspace: BTreeSet<&str> = packages
        .iter()
        .filter(|package| package.source.is_none())
        .map(|package| package.name.as_str())
        .collect();
    let identity = |package: &LockPackage| -> String {
        if workspace.contains(package.name.as_str()) {
            package.name.clone()
        } else {
            format!("{} {}", package.name, package.version)
        }
    };
    let resolve = |reference: &str| -> Vec<&LockPackage> {
        let mut parts = reference.split(' ');
        let name = parts.next().unwrap_or_default();
        let version = parts.next();
        packages
            .iter()
            .filter(|package| package.name == name && version.is_none_or(|v| package.version == v))
            .collect()
    };

    let mut closure: BTreeMap<String, String> = BTreeMap::new();
    let mut pending: Vec<&LockPackage> = packages
        .iter()
        .filter(|package| package.name == WORKER_CRATE)
        .collect();
    while let Some(package) = pending.pop() {
        let key = identity(package);
        if closure.contains_key(&key) {
            continue;
        }
        let mut dependencies: Vec<String> = package
            .dependencies
            .iter()
            .map(|reference| {
                resolve(reference)
                    .first()
                    .map_or_else(|| reference.clone(), |dep| identity(dep))
            })
            .collect();
        dependencies.sort();
        closure.insert(
            key.clone(),
            format!(
                "{key}|{}|{}|{}",
                package.source.as_deref().unwrap_or(""),
                package.checksum.as_deref().unwrap_or(""),
                dependencies.join(",")
            ),
        );
        for reference in &package.dependencies {
            pending.extend(resolve(reference));
        }
    }
    closure.values().map(|line| format!("{line}\n")).collect()
}

fn parse_lock(lock: &str) -> Vec<LockPackage> {
    lock.split("[[package]]")
        .skip(1)
        .map(|block| {
            let mut name = String::new();
            let mut version = String::new();
            let mut source = None;
            let mut checksum = None;
            let mut dependencies = Vec::new();
            let mut in_dependencies = false;
            for line in block.lines() {
                let trimmed = line.trim();
                if in_dependencies {
                    dependencies.extend(quoted(trimmed));
                    if trimmed.ends_with(']') {
                        in_dependencies = false;
                    }
                } else if let Some(value) = assigned(line, "name") {
                    name = value;
                } else if let Some(value) = assigned(line, "version") {
                    version = value;
                } else if let Some(value) = assigned(line, "source") {
                    source = Some(value);
                } else if let Some(value) = assigned(line, "checksum") {
                    checksum = Some(value);
                } else if let Some(rest) = line.strip_prefix("dependencies = [") {
                    dependencies.extend(quoted(rest));
                    in_dependencies = !rest.trim_end().ends_with(']');
                }
            }
            LockPackage {
                name,
                version,
                source,
                checksum,
                dependencies,
            }
        })
        .collect()
}

/// The value of a top-level `key = "value"` line of a package table.
fn assigned(line: &str, key: &str) -> Option<String> {
    let rest = line.strip_prefix(key)?.strip_prefix(" = \"")?;
    Some(rest.split('"').next().unwrap_or_default().to_owned())
}

/// Every double-quoted string in `text`.
fn quoted(text: &str) -> Vec<String> {
    text.split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::worker_lock_closure;

    const LOCK: &str = r#"
[[package]]
name = "fm-semantic-worker"
version = "0.8.0-14"
dependencies = [
 "serde",
 "fm-semantic-protocol",
]

[[package]]
name = "fm-semantic-protocol"
version = "0.8.0-14"
dependencies = [
 "prost",
]

[[package]]
name = "prost"
version = "0.13.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "aaaa"

[[package]]
name = "serde"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "bbbb"
"#;

    #[test]
    fn a_workspace_version_bump_does_not_change_the_worker_closure() {
        let bumped = LOCK.replace("0.8.0-14", "0.8.0-15");
        assert_eq!(worker_lock_closure(LOCK), worker_lock_closure(&bumped));
    }

    #[test]
    fn a_dependency_the_worker_does_not_reach_does_not_change_the_closure() {
        let extended = format!(
            "{LOCK}\n[[package]]\nname = \"objc2\"\nversion = \"0.6.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"cccc\"\n"
        );
        assert_eq!(worker_lock_closure(LOCK), worker_lock_closure(&extended));
    }

    #[test]
    fn a_worker_dependency_change_changes_the_closure() {
        let upgraded = LOCK.replace("1.0.0", "1.0.1");
        assert_ne!(worker_lock_closure(LOCK), worker_lock_closure(&upgraded));
    }

    #[test]
    fn the_closure_lists_only_reachable_packages() {
        let closure = worker_lock_closure(LOCK);
        assert!(closure.contains("fm-semantic-worker|"));
        assert!(closure.contains("prost 0.13.0|"));
        assert!(closure.contains("serde 1.0.0|"));
        assert!(!closure.contains("objc2"));
    }
}
