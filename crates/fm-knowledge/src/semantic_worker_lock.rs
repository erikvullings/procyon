//! The part of `Cargo.lock` that builds the semantic worker, for the release candidate
//! fingerprint. It mirrors `semanticWorkerLockClosure` in `scripts/check-desktop-gemma-release.mjs`,
//! the rule the desktop gate and `resign-gemma-candidate.mjs` use, so an unrelated lock change
//! (a new desktop-only dependency) cannot make the evaluation and the gate disagree about whether
//! the worker changed. Every reachable package is identified by name, version and source, so a
//! release version bump (embedded in bundle metadata), a path dependency update, or a
//! same-name package from another source all change the closure.

use std::collections::BTreeMap;

const WORKER_CRATE: &str = "fm-semantic-worker";

#[derive(Debug)]
struct LockPackage {
    name: String,
    version: String,
    source: Option<String>,
    checksum: Option<String>,
    dependencies: Vec<String>,
}

/// A dependency reference as Cargo writes it: `name`, `name version`, or
/// `name version (source)` when several locked versions or sources share the name.
struct Reference<'a> {
    name: &'a str,
    version: Option<&'a str>,
    source: Option<&'a str>,
}

impl<'a> Reference<'a> {
    fn parse(text: &'a str) -> Self {
        let mut parts = text.split_whitespace();
        let name = parts.next().unwrap_or_default();
        let mut version = None;
        let mut source = None;
        for part in parts {
            if let Some(inner) = part
                .strip_prefix('(')
                .and_then(|rest| rest.strip_suffix(')'))
            {
                source = Some(inner);
            } else if version.is_none() {
                version = Some(part);
            }
        }
        Self {
            name,
            version,
            source,
        }
    }

    fn matches(&self, package: &LockPackage) -> bool {
        package.name == self.name
            && self
                .version
                .is_none_or(|version| package.version == version)
            && self
                .source
                .is_none_or(|source| package.source.as_deref() == Some(source))
    }
}

fn identity(package: &LockPackage) -> String {
    format!(
        "{} {} {}",
        package.name,
        package.version,
        package.source.as_deref().unwrap_or("")
    )
}

/// Canonical text of every locked package the worker can reach, one line per package in
/// lock-file identity order.
#[must_use]
pub fn worker_lock_closure(lock: &str) -> String {
    let packages = parse_lock(lock);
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
                packages
                    .iter()
                    .find(|candidate| Reference::parse(reference).matches(candidate))
                    .map_or_else(|| reference.clone(), identity)
            })
            .collect();
        dependencies.sort();
        closure.insert(
            key.clone(),
            format!(
                "{key}|{}|{}",
                package.checksum.as_deref().unwrap_or(""),
                dependencies.join(",")
            ),
        );
        for reference in &package.dependencies {
            let reference = Reference::parse(reference);
            pending.extend(
                packages
                    .iter()
                    .filter(|candidate| reference.matches(candidate)),
            );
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
    fn a_workspace_version_bump_changes_the_worker_closure() {
        let bumped = LOCK.replace("0.8.0-14", "0.8.0-15");
        assert_ne!(worker_lock_closure(LOCK), worker_lock_closure(&bumped));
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
    fn a_path_dependency_version_change_changes_the_closure() {
        let path_dependency = LOCK.replace(
            " \"fm-semantic-protocol\",\n]",
            " \"fm-semantic-protocol\",\n \"local-helper\",\n]",
        ) + "\n[[package]]\nname = \"local-helper\"\nversion = \"0.1.0\"\n";
        let bumped = path_dependency.replace(
            "name = \"local-helper\"\nversion = \"0.1.0\"",
            "name = \"local-helper\"\nversion = \"0.1.1\"",
        );
        assert_ne!(
            worker_lock_closure(&path_dependency),
            worker_lock_closure(&bumped)
        );
    }

    #[test]
    fn a_same_name_package_from_another_source_selected_by_the_worker_changes_the_closure() {
        let other_source = "[[package]]\nname = \"serde\"\nversion = \"1.0.0\"\nsource = \"registry+https://example.test/index\"\nchecksum = \"dddd\"\n";
        let with_other = format!("{LOCK}\n{other_source}");
        let selected = with_other.replace(
            " \"serde\",\n",
            " \"serde 1.0.0 (registry+https://example.test/index)\",\n",
        );
        let altered = selected.replace("checksum = \"dddd\"", "checksum = \"eeee\"");
        assert_ne!(
            worker_lock_closure(&selected),
            worker_lock_closure(&altered)
        );
    }

    #[test]
    fn the_closure_lists_only_reachable_packages() {
        let closure = worker_lock_closure(LOCK);
        assert!(closure.contains("fm-semantic-worker 0.8.0-14 |"));
        assert!(closure.contains("prost 0.13.0 registry+"));
        assert!(closure.contains("serde 1.0.0 registry+"));
        assert!(!closure.contains("objc2"));
    }
}
