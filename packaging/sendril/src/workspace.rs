//! The folder the agent works in, and the one place that turns a path the model wrote into a path
//! on disk.
//!
//! A path is accepted when it is relative, stays inside the folder after `..` is resolved, names
//! no secret file or credential folder, and still lies inside the folder once every symbolic link
//! on the way is followed. Nothing else in the program opens a model-supplied path.

use std::io;
use std::path::{Component, Path, PathBuf};

use sendril_agent::normalize_footprint_path;
use sendril_agent::paths::{is_credential_folder, is_secret_name};
use thiserror::Error;

/// Why a path is not usable. The text goes to the model.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PathError {
    /// Absolute, leaving the folder, or naming secrets (the harness's own wording).
    #[error("{0}")]
    Refused(String),
    /// A link on the way leads out of the folder.
    #[error("{0} leads outside the working folder.")]
    LinkOutside(String),
    /// Nothing there.
    #[error("{0} does not exist.")]
    Missing(String),
    /// The path cannot be examined.
    #[error("{path} cannot be used: {reason}")]
    Unreadable {
        /// The path as written.
        path: String,
        /// What the system said.
        reason: String,
    },
}

/// A path inside the workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspacePath {
    /// Relative to the folder, `/`-separated, empty for the folder itself.
    relative: String,
    /// Where it is, links resolved.
    absolute: PathBuf,
}

impl WorkspacePath {
    /// The path relative to the folder; empty for the folder itself.
    pub fn relative(&self) -> &str {
        &self.relative
    }

    /// The location on disk.
    pub fn absolute(&self) -> &Path {
        &self.absolute
    }

    /// The name for messages: the relative path, or `.` for the folder.
    pub fn display(&self) -> &str {
        if self.relative.is_empty() {
            "."
        } else {
            &self.relative
        }
    }
}

/// The working folder.
#[derive(Debug, Clone)]
pub struct Workspace {
    root: PathBuf,
}

impl Workspace {
    /// Opens `folder`, which must be an existing directory.
    pub fn open(folder: &Path) -> io::Result<Self> {
        let root = folder.canonicalize()?;
        if !root.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                "not a directory",
            ));
        }
        Ok(Self { root })
    }

    /// The folder, links resolved.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The path as the folder-relative `/` text of `absolute`, when it lies inside.
    pub fn relative_of(&self, absolute: &Path) -> Option<String> {
        let rest = absolute.strip_prefix(&self.root).ok()?;
        Some(join_components(rest))
    }

    /// The lexical part of the check: relative, inside, no secrets.
    fn normalized(path: &str) -> Result<String, PathError> {
        normalize_footprint_path(path).map_err(PathError::Refused)
    }

    /// The existing file or folder `path` names, with every link followed and re-checked.
    pub fn existing(&self, path: &str) -> Result<WorkspacePath, PathError> {
        let relative = Self::normalized(path)?;
        let joined = self.root.join(&relative);
        let absolute = joined.canonicalize().map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => PathError::Missing(path.trim().to_owned()),
            _ => PathError::Unreadable {
                path: path.trim().to_owned(),
                reason: error.to_string(),
            },
        })?;
        self.inside(path, absolute)
    }

    /// The file or folder `path` names, itself: a symbolic link there is refused, so that a move
    /// or a removal never acts on what it points to.
    pub fn entry(&self, path: &str) -> Result<WorkspacePath, PathError> {
        let relative = Self::normalized(path)?;
        if relative.is_empty() {
            return Err(PathError::Refused(
                "that is the working folder itself.".to_owned(),
            ));
        }
        if std::fs::symlink_metadata(self.root.join(&relative))
            .is_ok_and(|metadata| metadata.file_type().is_symlink())
        {
            return Err(PathError::Refused(format!(
                "{} is a symbolic link, which is not moved, copied or deleted here.",
                path.trim()
            )));
        }
        self.existing(path)
    }

    /// Where a file the model wants to write goes: its folder must exist (the caller creates
    /// missing ones with [`Workspace::create_parents`]), the file may not exist yet. A link in
    /// the place of the file is refused: a write must not go through it.
    pub fn for_writing(&self, path: &str) -> Result<WorkspacePath, PathError> {
        let relative = Self::normalized(path)?;
        if relative.is_empty() {
            return Err(PathError::Refused(
                "that is the working folder, not a file.".to_owned(),
            ));
        }
        let joined = self.root.join(&relative);
        if let Ok(metadata) = std::fs::symlink_metadata(&joined)
            && metadata.file_type().is_symlink()
        {
            return Err(PathError::LinkOutside(path.trim().to_owned()));
        }
        // The deepest folder that exists decides whether the file may go there.
        let mut existing = joined.as_path();
        let mut missing = Vec::new();
        while !existing.exists() {
            let Some(name) = existing.file_name() else {
                break;
            };
            missing.push(name.to_owned());
            let Some(parent) = existing.parent() else {
                break;
            };
            existing = parent;
        }
        let base = existing
            .canonicalize()
            .map_err(|error| PathError::Unreadable {
                path: path.trim().to_owned(),
                reason: error.to_string(),
            })?;
        let mut absolute = base;
        for name in missing.iter().rev() {
            absolute.push(name);
        }
        self.inside(path, absolute)
    }

    /// Creates the folders above `target`, which `for_writing` accepted.
    pub fn create_parents(target: &WorkspacePath) -> io::Result<()> {
        match target.absolute.parent() {
            Some(parent) => std::fs::create_dir_all(parent),
            None => Ok(()),
        }
    }

    /// `absolute` as a workspace path, when it lies inside the folder and names no secrets once
    /// the links are resolved.
    fn inside(&self, written: &str, absolute: PathBuf) -> Result<WorkspacePath, PathError> {
        let Some(relative) = self.relative_of(&absolute) else {
            return Err(PathError::LinkOutside(written.trim().to_owned()));
        };
        let parts: Vec<&str> = relative
            .split('/')
            .filter(|part| !part.is_empty())
            .collect();
        let secret_name = parts.last().is_some_and(|name| is_secret_name(name));
        if secret_name || parts.iter().any(|part| is_credential_folder(part)) {
            return Err(PathError::Refused(format!(
                "{} may hold secrets.",
                written.trim()
            )));
        }
        Ok(WorkspacePath { relative, absolute })
    }
}

/// The components of a relative path joined with `/`.
fn join_components(path: &Path) -> String {
    path.components()
        .filter_map(|component| match component {
            Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace() -> (tempfile::TempDir, Workspace) {
        let folder = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(folder.path().join("src")).expect("folder");
        std::fs::write(folder.path().join("src/main.rs"), "fn main() {}").expect("file");
        let workspace = Workspace::open(folder.path()).expect("workspace");
        (folder, workspace)
    }

    #[test]
    fn a_relative_path_inside_resolves() {
        let (_folder, workspace) = workspace();
        let path = workspace.existing("src/main.rs").expect("inside");
        assert_eq!(path.relative(), "src/main.rs");
        assert!(path.absolute().is_file());
        assert_eq!(workspace.existing(".").expect("root").display(), ".");
        assert_eq!(
            workspace
                .existing("./src/../src")
                .expect("folder")
                .relative(),
            "src"
        );
    }

    #[test]
    fn leaving_the_folder_is_refused_however_it_is_written() {
        let (folder, workspace) = workspace();
        let outside = folder
            .path()
            .parent()
            .expect("parent")
            .display()
            .to_string();
        for path in [
            "..",
            "../x",
            "src/../../x",
            outside.as_str(),
            "/etc/passwd",
            "C:\\x",
        ] {
            assert!(
                matches!(workspace.existing(path), Err(PathError::Refused(_))),
                "{path}"
            );
            assert!(workspace.for_writing(path).is_err(), "{path}");
        }
    }

    #[test]
    fn secret_files_and_credential_folders_are_refused() {
        let (folder, workspace) = workspace();
        std::fs::write(folder.path().join(".env"), "KEY=1").expect("file");
        std::fs::create_dir(folder.path().join(".ssh")).expect("folder");
        for path in [
            ".env",
            ".env.local",
            "server.pem",
            ".ssh",
            ".ssh/config",
            "a/id_rsa",
        ] {
            assert!(
                matches!(workspace.existing(path), Err(PathError::Refused(_))),
                "{path}"
            );
            assert!(workspace.for_writing(path).is_err(), "{path}");
        }
    }

    #[test]
    fn a_missing_file_is_reported_as_missing() {
        let (_folder, workspace) = workspace();
        assert_eq!(
            workspace.existing("nope.txt"),
            Err(PathError::Missing("nope.txt".into()))
        );
    }

    #[test]
    fn a_new_file_in_a_missing_folder_may_be_written() {
        let (_folder, workspace) = workspace();
        let target = workspace.for_writing("new/deep/file.txt").expect("inside");
        assert_eq!(target.relative(), "new/deep/file.txt");
        Workspace::create_parents(&target).expect("folders");
        assert!(target.absolute().parent().expect("parent").is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_folder_is_refused_for_reading_and_writing() {
        let (folder, workspace) = workspace();
        let outside = tempfile::tempdir().expect("tempdir");
        std::fs::write(outside.path().join("secret.txt"), "x").expect("file");
        std::os::unix::fs::symlink(outside.path(), folder.path().join("link")).expect("link");
        std::os::unix::fs::symlink(
            outside.path().join("secret.txt"),
            folder.path().join("file-link"),
        )
        .expect("link");
        for path in ["link", "link/secret.txt", "file-link"] {
            assert!(
                matches!(workspace.existing(path), Err(PathError::LinkOutside(_))),
                "{path}"
            );
        }
        assert!(workspace.for_writing("link/new.txt").is_err());
        assert!(workspace.for_writing("file-link").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_inside_the_folder_is_followed() {
        let (folder, workspace) = workspace();
        std::os::unix::fs::symlink(folder.path().join("src"), folder.path().join("alias"))
            .expect("link");
        assert_eq!(
            workspace
                .existing("alias/main.rs")
                .expect("inside")
                .relative(),
            "src/main.rs"
        );
    }
}
