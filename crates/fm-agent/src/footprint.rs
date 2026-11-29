//! What a tool call reads and changes (task 0367), so the turn loop can run calls on different
//! files together and keep the order of calls that touch the same file.
//!
//! A footprint is declared per call, from its arguments. A tool that declares none keeps its
//! [`ToolEffect`](crate::ToolEffect): read-only tools read anything and change nothing, all others
//! may change anything and so run alone.

use crate::paths::{is_credential_folder, is_secret_name};

/// A set of places in the working folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// Nothing.
    Nothing,
    /// These paths, relative to the working folder, each with everything under it. The empty path
    /// is the working folder itself.
    Paths(Vec<String>),
    /// Anything, including what cannot be named.
    Anything,
}

impl Scope {
    /// One path.
    pub fn path(path: impl Into<String>) -> Self {
        Self::Paths(vec![path.into()])
    }

    fn overlaps(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Nothing, _) | (_, Self::Nothing) => false,
            (Self::Anything, _) | (_, Self::Anything) => true,
            (Self::Paths(left), Self::Paths(right)) => left.iter().any(|a| {
                right
                    .iter()
                    .any(|b| is_same_or_under(a, b) || is_same_or_under(b, a))
            }),
        }
    }
}

/// Whether `path` is `folder` or lies under it, by whole components.
fn is_same_or_under(path: &str, folder: &str) -> bool {
    folder.is_empty()
        || path == folder
        || path
            .strip_prefix(folder)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// What one call reads and what it changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Footprint {
    /// What the call looks at.
    pub reads: Scope,
    /// What the call may change.
    pub writes: Scope,
}

impl Footprint {
    /// The footprint of a tool that declares none: read-only tools read anything, all others may
    /// touch anything.
    pub fn for_effect(effect: crate::ToolEffect) -> Self {
        match effect {
            crate::ToolEffect::ReadOnly => Self::read_anything(),
            crate::ToolEffect::Exclusive => Self::anything(),
        }
    }

    /// Looks at anything, changes nothing: the footprint of a [`ReadOnly`](crate::ToolEffect)
    /// tool.
    pub fn read_anything() -> Self {
        Self {
            reads: Scope::Anything,
            writes: Scope::Nothing,
        }
    }

    /// May touch anything: conflicts with every other call.
    pub fn anything() -> Self {
        Self {
            reads: Scope::Anything,
            writes: Scope::Anything,
        }
    }

    /// Only reads `path`.
    pub fn reading(path: impl Into<String>) -> Self {
        Self {
            reads: Scope::path(path),
            writes: Scope::Nothing,
        }
    }

    /// Changes only `path` (and reads it).
    pub fn writing(path: impl Into<String>) -> Self {
        let path = path.into();
        Self {
            reads: Scope::path(path.clone()),
            writes: Scope::path(path),
        }
    }

    /// Whether the two calls must not run together: one changes what the other reads or changes.
    pub fn conflicts_with(&self, other: &Self) -> bool {
        self.writes.overlaps(&other.reads)
            || self.writes.overlaps(&other.writes)
            || other.writes.overlaps(&self.reads)
    }
}

/// The path as the sandbox rules read it without touching the disk: relative to the working
/// folder, `.` and `..` resolved, never leaving the folder, no secret file and no credential
/// folder. Hosts add symlink resolution through [`FileTools::footprint_path`](crate::FileTools).
pub fn normalize_footprint_path(path: &str) -> Result<String, String> {
    let path = path.trim();
    let outside = || format!("{path} is outside the working folder.");
    if path.starts_with(['/', '\\']) || path.as_bytes().get(1) == Some(&b':') {
        return Err(outside());
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop().ok_or_else(outside)?;
            }
            part if is_credential_folder(part) => {
                return Err(format!("{path} is not available."));
            }
            part => parts.push(part),
        }
    }
    if let Some(name) = parts.last()
        && is_secret_name(name)
    {
        return Err(format!("{path} may hold secrets."));
    }
    Ok(parts.join("/"))
}

#[cfg(test)]
mod tests;
