//! Bounded, create-only text file writes in the working directory (tasks 0371, 0393): any text
//! file at a relative path, missing folders created, never over an existing file.

use std::sync::Arc;

use fm_domain::Location;
use fm_vfs::{FileSystemProvider, ProviderRegistry, VfsError, WriteOptions};
use thiserror::Error;
use tokio::io::AsyncWriteExt as _;
use tokio_util::sync::CancellationToken;

use sendril_agent::paths::{is_credential_folder, is_secret_name};

use super::is_document;
use sendril_agent::redact_secrets;

/// Largest file the assistant creates.
pub(crate) const MAX_FILE_BYTES: usize = 256 * 1024;
/// Most files created for one question.
pub(crate) const MAX_FILES_PER_QUESTION: usize = 50;
/// Most bytes created for one question, all files together.
pub(crate) const MAX_BYTES_PER_QUESTION: usize = 1024 * 1024;
/// Longest name of one file or folder, in characters.
const MAX_NAME_CHARS: usize = 100;
/// Most folder levels in a path.
const MAX_DEPTH: usize = 16;
/// Name suffixes tried before giving up when the name is taken.
const MAX_SUFFIX: u32 = 99;
/// Files a shell or login reads on start: never written, so a working folder that is the home
/// folder cannot be used to run something later.
const STARTUP_FILES: &[&str] = &[
    ".bashrc",
    ".bash_profile",
    ".bash_login",
    ".bash_logout",
    ".profile",
    ".zshrc",
    ".zshenv",
    ".zprofile",
    ".zlogin",
    ".zlogout",
    ".cshrc",
    ".tcshrc",
    ".login",
    ".inputrc",
    ".xprofile",
    ".xinitrc",
];

/// Why a file was not created. Shown to the model as `Error: ...`.
#[derive(Debug, Error, PartialEq, Eq)]
pub(crate) enum WriteError {
    #[error(
        "{0} is not an allowed path. Use a relative path inside the working folder such as \
         notes/summary.md: no `..`, no `.git` folder, no shell startup files, nothing that looks \
         like it holds secrets."
    )]
    Name(String),
    #[error("The file is larger than {} KiB.", MAX_FILE_BYTES / 1024)]
    TooLarge,
    #[error(
        "The limit for this question is reached ({MAX_FILES_PER_QUESTION} files or {} KiB). \
         Ask the person before creating more.",
        MAX_BYTES_PER_QUESTION / 1024
    )]
    QuestionLimit,
    #[error("The working folder is not usable.")]
    Folder,
    #[error("{0} could not be created.")]
    Failed(String),
    #[error(
        "{0} already exists. Use edit_file or multi_edit to change it, or write_file with \
         overwrite: true to replace it."
    )]
    Exists(String),
}

/// A file that was created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Created {
    /// The name it got, which differs from the requested one when that was taken.
    pub(crate) name: String,
    pub(crate) tool_path: String,
    pub(crate) bytes: usize,
    /// Values replaced because they looked like secrets.
    pub(crate) redacted: usize,
}

impl Created {
    /// The line for the person.
    pub(crate) fn step(&self) -> String {
        format!("Created ./{} ({})", self.name, size_text(self.bytes))
    }

    /// The text for the model: the final name, which may differ from the requested one.
    pub(crate) fn result(&self) -> String {
        let mut text = format!(
            "Created {} ({}). Use this path with read_file or edit_file.",
            self.tool_path,
            size_text(self.bytes)
        );
        if self.redacted > 0 {
            text.push_str(&format!(
                " {} value(s) that looked like secrets were replaced with [redacted].",
                self.redacted
            ));
        }
        text
    }
}

fn size_text(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    }
}

/// Whether `name` is one folder or file name the assistant may use in a path.
fn valid_segment(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name.trim() == name
        && name.chars().count() <= MAX_NAME_CHARS
        && !name
            .chars()
            .any(|c| c.is_control() || "\\:*?\"<>|".contains(c))
        && !name.eq_ignore_ascii_case(".git")
        && !is_credential_folder(name)
}

/// Whether `path` is a relative file path the assistant may create: `/`-separated names that stay
/// in the folder, a file name that does not look like it holds secrets, no shell startup file.
pub(crate) fn valid_path(path: &str) -> bool {
    let segments: Vec<&str> = path.split('/').collect();
    let Some(name) = segments.last() else {
        return false;
    };
    let stem = name.rsplit_once('.').map_or(*name, |(stem, _)| stem);
    let lower = stem.to_ascii_lowercase();
    segments.len() <= MAX_DEPTH
        && segments.iter().all(|segment| valid_segment(segment))
        && !is_secret_name(name)
        && !STARTUP_FILES.contains(&name.to_ascii_lowercase().as_str())
        && !lower.contains("secret")
        && !lower.contains("password")
        && !lower.contains("credential")
        && !is_document(name)
}

/// Recognises a direct creation instruction naming this destination in the person's question.
pub(crate) fn explicit_destination(question: &str, name: &str) -> bool {
    question
        .split_inclusive(['\n', ';', '!', '?'])
        .any(|clause| {
            let words: Vec<_> = clause.split_whitespace().collect();
            !words.iter().any(|word| {
                matches!(
                    word.to_ascii_lowercase().as_str(),
                    "not" | "don't" | "never" | "without" | "if"
                )
            }) && words.iter().enumerate().any(|(index, word)| {
                if !matches!(
                    word.to_ascii_lowercase().as_str(),
                    "write" | "create" | "save"
                ) {
                    return false;
                }
                let tail = &words[index + 1..];
                let is_name = |word: &str| {
                    let word = word
                        .trim_end_matches(['.', ',', '!', '?', ';'])
                        .trim_matches(['`', '"', '\'']);
                    word == name || word.strip_prefix("./") == Some(name)
                };
                tail.first().is_some_and(|word| is_name(word))
                    || tail.windows(2).any(|pair| {
                        matches!(pair[0].to_ascii_lowercase().as_str(), "to" | "into" | "as")
                            && is_name(pair[1])
                    })
            })
        })
}

/// Whether a file at this path with this content may be written at all.
pub(crate) fn check(path: &str, content: &str) -> Result<(), WriteError> {
    if !valid_path(path) {
        return Err(WriteError::Name(path.to_owned()));
    }
    if content.len() > MAX_FILE_BYTES {
        return Err(WriteError::TooLarge);
    }
    Ok(())
}

/// Creates files in the shell working directory.
#[derive(Clone)]
pub(crate) struct FileWriter {
    provider: Arc<dyn FileSystemProvider>,
    root: Location,
    tool_prefix: String,
}

impl FileWriter {
    /// `None` when no provider serves the working folder.
    pub(crate) fn open(
        providers: &ProviderRegistry,
        working_directory: &str,
        tools_folder: &str,
    ) -> Option<Self> {
        let root = providers.parse(working_directory).ok()?;
        let provider = providers.resolve(&root).ok()?;
        let relative = working_directory
            .trim_end_matches('/')
            .strip_prefix(tools_folder.trim_end_matches('/'))
            .unwrap_or_default()
            .trim_matches('/');
        let tool_prefix = percent_encoding::percent_decode_str(relative)
            .decode_utf8_lossy()
            .into_owned();
        Some(Self {
            provider,
            root,
            tool_prefix,
        })
    }

    /// The path as the tools name it (relative to the tools folder).
    pub(crate) fn tool_path(&self, path: &str) -> String {
        if self.tool_prefix.is_empty() {
            path.to_owned()
        } else {
            format!("{}/{path}", self.tool_prefix)
        }
    }

    /// The folder `folders` below the working folder, created where missing.
    async fn folder(&self, folders: &[&str], path: &str) -> Result<Location, WriteError> {
        let mut location = self.root.clone();
        for folder in folders {
            match self
                .provider
                .create_directory(&location, folder, CancellationToken::new())
                .await
            {
                Ok(_) | Err(VfsError::AlreadyExists { .. }) => {}
                Err(_) => return Err(WriteError::Failed(path.to_owned())),
            }
            location = location
                .join(folder)
                .map_err(|_| WriteError::Name(path.to_owned()))?;
        }
        Ok(location)
    }

    /// Creates a new file at `path`, creating missing folders, optionally choosing a numbered
    /// suffix on collision.
    pub(crate) async fn create(
        &self,
        path: &str,
        content: &str,
        allow_suffix: bool,
    ) -> Result<Created, WriteError> {
        check(path, content)?;
        let (folders, name) = match path.rsplit_once('/') {
            Some((folders, name)) => (folders.split('/').collect::<Vec<_>>(), name),
            None => (Vec::new(), path),
        };
        let parent = self.folder(&folders, path).await?;
        let shown_folder = path.strip_suffix(name).unwrap_or_default();
        let text = redact_secrets(content);
        let redacted = text
            .matches("[redacted")
            .count()
            .saturating_sub(content.matches("[redacted").count());
        let numbered = |attempt: u32| match name.rsplit_once('.') {
            Some((stem, extension)) if !stem.is_empty() => format!("{stem}-{attempt}.{extension}"),
            _ => format!("{name}-{attempt}"),
        };
        for attempt in 1..=MAX_SUFFIX {
            let file = if attempt == 1 {
                name.to_owned()
            } else {
                numbered(attempt)
            };
            let candidate = format!("{shown_folder}{file}");
            let destination = parent
                .join(&file)
                .map_err(|_| WriteError::Name(path.to_owned()))?;
            match self
                .provider
                .open_write(
                    &destination,
                    WriteOptions {
                        overwrite: false,
                        ..Default::default()
                    },
                    CancellationToken::new(),
                )
                .await
            {
                Ok(mut stream) => {
                    let written = async {
                        stream.write_all(text.as_bytes()).await?;
                        stream.shutdown().await
                    }
                    .await;
                    return written
                        .map(|()| Created {
                            tool_path: self.tool_path(&candidate),
                            name: candidate.clone(),
                            bytes: text.len(),
                            redacted,
                        })
                        .map_err(|_| WriteError::Failed(candidate));
                }
                Err(VfsError::AlreadyExists { .. }) if allow_suffix => continue,
                Err(VfsError::AlreadyExists { .. }) => return Err(WriteError::Exists(candidate)),
                Err(_) => return Err(WriteError::Failed(candidate)),
            }
        }
        Err(WriteError::Failed(path.to_owned()))
    }
}

#[cfg(test)]
mod tests;
