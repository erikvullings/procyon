//! The agent's read-only tools (task 0336). They look only inside the terminal's working folder,
//! follow no symlink out of it, refuse files that usually hold secrets, and bound everything.

use std::fmt::Write as _;
use std::fs;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};

use fm_vfs::ProviderRegistry;
use thiserror::Error;

use super::path_from_location;
use super::remote::RemoteSandbox;
use sendril_agent::paths::{is_credential_folder, is_secret_name};
use sendril_agent::redact_secrets;

/// Most bytes of one file returned.
pub(crate) const MAX_READ_BYTES: usize = 32 * 1024;
/// Most folder entries listed.
pub(crate) const MAX_LISTED: usize = 200;
/// Most matching lines returned.
const MAX_MATCHES: usize = 50;
/// Most files a search looks into.
const MAX_SEARCHED_FILES: usize = 2000;
/// Largest file a search reads.
const MAX_SEARCHED_FILE_BYTES: u64 = 1024 * 1024;
/// Deepest folder level a search enters, so a symlink loop cannot recurse without end.
const MAX_SEARCH_DEPTH: usize = 12;
/// Folders a search never enters.
const SKIPPED_FOLDERS: &[&str] = &[".git", "node_modules", "target", ".venv", "dist"];

/// One read-only file tool call, after the registry has checked the arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FileCall {
    ListDir {
        path: String,
    },
    ReadFile {
        path: String,
        /// Byte offset to continue a file that an earlier read cut off.
        offset: Option<usize>,
    },
    Grep {
        pattern: String,
        path: Option<String>,
    },
    Glob {
        pattern: String,
        path: Option<String>,
    },
}

/// Why a tool could not do what the model asked. Shown to the model as `Error: ...`; a missing
/// path and one outside the folder read the same, so the model learns nothing about other paths.
#[derive(Debug, Error)]
pub(crate) enum ToolError {
    #[error("{0} is not available.")]
    NotAvailable(String),
    #[error("{0} is not a folder.")]
    NotFolder(String),
    #[error("{0} may hold secrets and is not read.")]
    Secret(String),
    #[error("{0} is not a regular text file.")]
    NotText(String),
    #[error("{0} cannot be read.")]
    Unreadable(String),
    #[error("{0}")]
    Document(String),
    #[error(
        "grep is not available for remote folders. Use read_file, or ask to run grep with run_command."
    )]
    RemoteGrep,
    #[error("glob is not available for remote folders. Use list_dir.")]
    RemoteGlob,
    #[error("{0} is not a valid glob: {1}")]
    BadGlob(String, String),
}

/// A file tool's result: its text, or its error as a failed call (task 0412), so the outcome a
/// host and a trajectory see agrees with the `Error: ` text the model reads.
pub(crate) fn file_output(step: String, result: Result<String, ToolError>) -> ToolOutput {
    match result {
        Ok(text) => ToolOutput::new(step, text),
        Err(error) => ToolOutput::error(step, error),
    }
}

pub(crate) use sendril_agent::ToolOutput;

/// A working folder the tools may look into.
#[derive(Debug, Clone)]
pub(crate) struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    /// `None` when the folder does not exist.
    pub(crate) fn new(root: &Path) -> Option<Self> {
        Some(Self {
            root: root.canonicalize().ok()?,
        })
    }

    /// Runs a read-only tool: a one-line description for the person, and the text for the model.
    pub(crate) fn run(&self, call: &FileCall) -> ToolOutput {
        let (step, result) = match call {
            FileCall::ListDir { path } => (format!("Listed {path}"), self.list_dir(path)),
            FileCall::ReadFile { path, offset } => (
                format!("Read {path}"),
                self.read_file(path, offset.unwrap_or(0)),
            ),
            FileCall::Grep { pattern, path } => (
                format!("Searched for {pattern}"),
                self.grep(pattern, path.as_deref().unwrap_or(".")),
            ),
            FileCall::Glob { pattern, path } => (
                format!("Found files matching {pattern}"),
                self.glob(pattern, path.as_deref().unwrap_or(".")),
            ),
        };
        file_output(step, result)
    }

    /// The text of a file inside the folder, for `@path` mentions. `None` when it cannot be read.
    pub(crate) fn read_text(&self, relative: &str) -> Option<String> {
        let path = self.resolve(relative).ok()?;
        read_text_file(&path, 0).ok()
    }

    /// The `file://` URL of a regular, non-secret file inside the folder, for document reads.
    fn document_url(&self, relative: &str) -> Result<String, ToolError> {
        let path = self.resolve(relative)?;
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if is_secret_name(&name) {
            return Err(ToolError::Secret(name));
        }
        if !fs::metadata(&path).is_ok_and(|metadata| metadata.is_file()) {
            return Err(ToolError::NotText(name));
        }
        url::Url::from_file_path(&path)
            .map(String::from)
            .map_err(|()| ToolError::Unreadable(name))
    }

    /// Whether `relative` is itself a symbolic link (not what it points to). A deletion removes the
    /// named entry, so a link, even one that stays inside the folder, is never deleted through
    /// `apply_patch`.
    fn is_link(&self, relative: &str) -> bool {
        let candidate = Path::new(relative.trim());
        let joined = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            self.root.join(candidate)
        };
        fs::symlink_metadata(joined).is_ok_and(|metadata| metadata.file_type().is_symlink())
    }

    /// `relative` for the footprint of a call (task 0367): checked like [`resolve`](Self::resolve)
    /// but the path may not exist yet (a file about to be written). The longest existing part is
    /// resolved through symlinks and must stay inside the folder; the rest is kept as written.
    pub(crate) fn footprint_path(&self, relative: &str) -> Result<String, String> {
        // The lexical check refuses names and escapes; the disk decides what `..` after a symlink
        // means, exactly as it does for the tool's own `resolve`.
        sendril_agent::normalize_footprint_path(relative)?;
        let outside = || format!("{relative} is outside the working folder.");
        let mut existing = self.root.join(relative.trim());
        let mut missing = Vec::new();
        let real = loop {
            match existing.canonicalize() {
                Ok(real) => break real,
                Err(_) => {
                    // A missing part cannot be resolved, so it may not hide a `..`.
                    let name = existing.file_name().ok_or_else(outside)?.to_owned();
                    if name == ".." {
                        return Err(outside());
                    }
                    missing.push(name);
                    if !existing.pop() {
                        return Err(outside());
                    }
                }
            }
        };
        let inside = real.strip_prefix(&self.root).map_err(|_| outside())?;
        let mut parts: Vec<String> = inside
            .components()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect();
        parts.extend(
            missing
                .iter()
                .rev()
                .map(|part| part.to_string_lossy().into_owned()),
        );
        if parts.iter().any(|part| is_credential_folder(part)) {
            return Err(format!("{relative} is not available."));
        }
        if let Some(name) = parts.last()
            && is_secret_name(name)
        {
            return Err(format!("{relative} may hold secrets."));
        }
        Ok(parts.join("/"))
    }

    /// The canonical path of `relative`, which must stay inside the folder and avoid credential
    /// folders. A missing path and an outside path give the same error.
    fn resolve(&self, relative: &str) -> Result<PathBuf, ToolError> {
        let unavailable = || ToolError::NotAvailable(relative.to_owned());
        let candidate = Path::new(relative.trim());
        let joined = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            self.root.join(candidate)
        };
        let real = joined.canonicalize().map_err(|_| unavailable())?;
        let inside = real.strip_prefix(&self.root).map_err(|_| unavailable())?;
        if inside
            .components()
            .any(|part| is_credential_folder(&part.as_os_str().to_string_lossy()))
        {
            return Err(unavailable());
        }
        Ok(real)
    }

    fn list_dir(&self, relative: &str) -> Result<String, ToolError> {
        let path = self.resolve(relative)?;
        let entries = fs::read_dir(&path).map_err(|_| ToolError::NotFolder(relative.to_owned()))?;
        let mut names: Vec<String> = entries
            .flatten()
            .map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                if entry.path().is_dir() {
                    format!("{name}/")
                } else {
                    name
                }
            })
            .collect();
        names.sort();
        let more = names.len().saturating_sub(MAX_LISTED);
        names.truncate(MAX_LISTED);
        if more > 0 {
            names.push(format!("... and {more} more"));
        }
        Ok(names.join("\n"))
    }

    fn read_file(&self, relative: &str, offset: usize) -> Result<String, ToolError> {
        let path = self.resolve(relative)?;
        Ok(redact_secrets(&read_text_file(&path, offset)?))
    }

    /// Files below `relative` whose path (relative to it, `/`-separated) matches `pattern`, newest
    /// first. What ignore files exclude (`.gitignore`, `.ignore`, the global git excludes) and the
    /// folders a search never enters are skipped, links are not followed, and credential folders
    /// and secret names are left out.
    fn glob(&self, pattern: &str, relative: &str) -> Result<String, ToolError> {
        let start = self.resolve(relative)?;
        if !start.is_dir() {
            return Err(ToolError::NotFolder(relative.to_owned()));
        }
        let matcher = globset::GlobBuilder::new(pattern)
            .literal_separator(true)
            .build()
            .map_err(|error| ToolError::BadGlob(pattern.to_owned(), error.kind().to_string()))?
            .compile_matcher();
        let mut found: Vec<(std::time::SystemTime, String)> = Vec::new();
        let mut visited = 0;
        let walker = ignore::WalkBuilder::new(&start)
            .follow_links(false)
            .hidden(false)
            .max_depth(Some(MAX_SEARCH_DEPTH))
            .require_git(false)
            .filter_entry(|entry| {
                let name = entry.file_name().to_string_lossy();
                !is_credential_folder(&name) && !SKIPPED_FOLDERS.contains(&name.as_ref())
            })
            .build();
        for entry in walker.flatten() {
            visited += 1;
            if visited > MAX_SEARCHED_FILES * 10 || found.len() >= MAX_SEARCHED_FILES {
                break;
            }
            if !entry.file_type().is_some_and(|kind| kind.is_file()) {
                continue;
            }
            let Ok(inside) = entry.path().strip_prefix(&start) else {
                continue;
            };
            let candidate = inside
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            if is_secret_name(&entry.file_name().to_string_lossy()) || !matcher.is_match(&candidate)
            {
                continue;
            }
            let modified = entry
                .metadata()
                .ok()
                .and_then(|metadata| metadata.modified().ok())
                .unwrap_or(std::time::UNIX_EPOCH);
            let shown = match relative.trim().trim_matches('/') {
                "" | "." => candidate,
                prefix => format!("{prefix}/{candidate}"),
            };
            found.push((modified, shown));
        }
        if found.is_empty() {
            return Ok("No files match.".to_owned());
        }
        found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let more = found.len().saturating_sub(MAX_LISTED);
        let mut lines: Vec<String> = found
            .into_iter()
            .take(MAX_LISTED)
            .map(|(_, path)| path)
            .collect();
        if more > 0 {
            lines.push(format!("... and {more} more; narrow the pattern."));
        }
        Ok(lines.join("\n"))
    }

    fn grep(&self, pattern: &str, relative: &str) -> Result<String, ToolError> {
        let start = self.resolve(relative)?;
        let needle = pattern.to_lowercase();
        let mut matches = Vec::new();
        let mut budget = MAX_SEARCHED_FILES;
        self.search(&start, &needle, &mut matches, &mut budget, 0);
        Ok(if matches.is_empty() {
            "No matches.".to_owned()
        } else {
            redact_secrets(&matches.join("\n"))
        })
    }

    fn search(
        &self,
        folder: &Path,
        needle: &str,
        matches: &mut Vec<String>,
        budget: &mut usize,
        depth: usize,
    ) {
        if depth > MAX_SEARCH_DEPTH {
            return;
        }
        let mut entries: Vec<PathBuf> = if folder.is_dir() {
            match fs::read_dir(folder) {
                Ok(entries) => entries.flatten().map(|entry| entry.path()).collect(),
                Err(_) => return,
            }
        } else {
            vec![folder.to_path_buf()]
        };
        entries.sort();
        for path in entries {
            if matches.len() >= MAX_MATCHES || *budget == 0 {
                return;
            }
            // A symlink is followed only when it stays inside the folder; names are the real ones.
            let Ok(real) = path.canonicalize() else {
                continue;
            };
            let Ok(inside) = real.strip_prefix(&self.root) else {
                continue;
            };
            if inside
                .components()
                .any(|part| is_credential_folder(&part.as_os_str().to_string_lossy()))
            {
                continue;
            }
            let name = real
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            if real.is_dir() {
                if !SKIPPED_FOLDERS.contains(&name.as_str()) {
                    self.search(&real, needle, matches, budget, depth + 1);
                }
                continue;
            }
            if is_secret_name(&name)
                || fs::metadata(&real).map_or(true, |meta| meta.len() > MAX_SEARCHED_FILE_BYTES)
            {
                continue;
            }
            *budget -= 1;
            let Ok(text) = read_text_file(&real, 0) else {
                continue;
            };
            // Forward slashes on every platform, so the model sees one stable path form.
            let shown = real
                .strip_prefix(&self.root)
                .unwrap_or(&real)
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            for (number, text_line) in text.lines().enumerate() {
                if text_line.to_lowercase().contains(needle) {
                    matches.push(format!("{shown}:{}: {}", number + 1, text_line.trim()));
                    if matches.len() >= MAX_MATCHES {
                        return;
                    }
                }
            }
        }
    }
}

/// A bounded regular text file. Special files (a FIFO would block), binary files and
/// secret-looking names are refused.
fn read_text_file(path: &Path, offset: usize) -> Result<String, ToolError> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    if is_secret_name(&name) {
        return Err(ToolError::Secret(name));
    }
    let metadata = fs::metadata(path).map_err(|_| ToolError::Unreadable(name.clone()))?;
    if !metadata.is_file() {
        return Err(ToolError::NotText(name));
    }
    let mut file = fs::File::open(path).map_err(|_| ToolError::Unreadable(name.clone()))?;
    if offset > 0 {
        file.seek(SeekFrom::Start(offset as u64))
            .map_err(|_| ToolError::Unreadable(name.clone()))?;
    }
    let mut buffer = Vec::new();
    file.take(MAX_READ_BYTES as u64 + 1)
        .read_to_end(&mut buffer)
        .map_err(|_| ToolError::Unreadable(name.clone()))?;
    text_from_bytes(buffer, &name, offset)
}

/// The text of at most `MAX_READ_BYTES + 1` bytes read from a file: binary content is refused and
/// anything past the limit is cut with a marker.
pub(crate) fn text_from_bytes(
    mut buffer: Vec<u8>,
    name: &str,
    offset: usize,
) -> Result<String, ToolError> {
    if buffer.contains(&0) {
        return Err(ToolError::NotText(name.to_owned()));
    }
    let truncated = buffer.len() > MAX_READ_BYTES;
    buffer.truncate(MAX_READ_BYTES);
    let mut text = String::from_utf8_lossy(&buffer).into_owned();
    if truncated {
        let _ = write!(
            text,
            "\n[truncated at byte {next}: call read_file with \"offset\":{next} to continue]",
            next = offset + MAX_READ_BYTES
        );
    }
    Ok(text)
}

/// The text of a `read_file` page without its cut-off note, and the offset the note names to
/// continue at; `None` when the page is the end of the file.
pub(crate) fn continuation(page: &str) -> (&str, Option<usize>) {
    const NOTE: &str = "\n[truncated at byte ";
    let Some(at) = page.rfind(NOTE) else {
        return (page, None);
    };
    let next = page[at + NOTE.len()..]
        .split(':')
        .next()
        .and_then(|number| number.parse().ok());
    match next {
        Some(next) => (&page[..at], Some(next)),
        None => (page, None),
    }
}

/// Where the tools look: a local folder, or one on another machine through its provider.
#[derive(Clone)]
pub(crate) enum ToolHost {
    Local(Sandbox),
    Remote(RemoteSandbox),
}

impl ToolHost {
    /// The location of a document file the tools may read, checked like `read_file`.
    pub(crate) async fn document_location(
        &self,
        providers: &ProviderRegistry,
        relative: &str,
    ) -> Result<fm_domain::Location, ToolError> {
        match self {
            Self::Local(sandbox) => {
                let url = sandbox.document_url(relative)?;
                providers
                    .parse(&url)
                    .map_err(|_| ToolError::Unreadable(relative.to_owned()))
            }
            Self::Remote(remote) => remote.document_location(relative).await,
        }
    }

    /// The location of the regular, non-secret file a deletion removes: like
    /// [`document_location`](Self::document_location), and never a symbolic link or a folder.
    pub(crate) async fn delete_location(
        &self,
        providers: &ProviderRegistry,
        relative: &str,
    ) -> Result<fm_domain::Location, ToolError> {
        if let Self::Local(sandbox) = self
            && sandbox.is_link(relative)
        {
            return Err(ToolError::NotText(relative.to_owned()));
        }
        self.document_location(providers, relative).await
    }

    /// The folder on this computer, for commands (task 0392); `None` for one on another machine.
    pub(crate) fn local_root(&self) -> Option<&Path> {
        match self {
            Self::Local(sandbox) => Some(&sandbox.root),
            Self::Remote(_) => None,
        }
    }

    /// `None` when the working folder cannot be reached.
    pub(crate) fn open(providers: &ProviderRegistry, working_directory: &str) -> Option<Self> {
        match path_from_location(working_directory) {
            Some(path) => Sandbox::new(&path).map(Self::Local),
            None => RemoteSandbox::new(providers, working_directory).map(Self::Remote),
        }
    }

    /// `relative` as the footprint of a call: inside the folder, symlinks resolved for a local
    /// folder (remote folders are checked by name only).
    pub(crate) fn footprint_path(&self, relative: &str) -> Result<String, String> {
        match self {
            Self::Local(sandbox) => sandbox.footprint_path(relative),
            Self::Remote(_) => sendril_agent::normalize_footprint_path(relative),
        }
    }

    /// Runs one read-only tool.
    pub(crate) async fn run(&self, call: FileCall) -> ToolOutput {
        match self {
            Self::Local(sandbox) => {
                let sandbox = sandbox.clone();
                tokio::task::spawn_blocking(move || sandbox.run(&call))
                    .await
                    .unwrap_or_else(|_| ToolOutput::error("Tool", "the tool failed."))
            }
            Self::Remote(remote) => remote.run(&call).await,
        }
    }

    /// The text of a file inside the working folder, for `@path` mentions.
    pub(crate) async fn read_text(&self, relative: &str) -> Option<String> {
        match self {
            Self::Local(sandbox) => {
                let sandbox = sandbox.clone();
                let relative = relative.to_owned();
                tokio::task::spawn_blocking(move || sandbox.read_text(&relative))
                    .await
                    .ok()
                    .flatten()
            }
            Self::Remote(remote) => remote.read_text(relative).await,
        }
    }
}

#[cfg(test)]
mod tests;
