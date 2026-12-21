//! Server-side commands for the SFTP provider (task 0506): a copy within the server, a checksum
//! and a name search, each run on an SSH exec channel when the connection allows it.
//!
//! Every method answers "not possible here" (`None`/`false`) instead of failing when the
//! connection forbids commands, the tool is missing or the command fails, so the caller falls
//! back to the byte-streaming path, which always works.

use std::sync::Arc;
use std::time::Duration;

use fm_domain::{EntryKind, Location};
use fm_ssh::{ExecLimits, ExecOutput, SshSession};
use fm_vfs::{
    CopyControl, DirectoryPage, EntryRef, HashAlgorithm, NativeHash, VfsError, decode_hex,
};
use tokio_util::sync::CancellationToken;

use crate::provider::{
    ParsedSftpLocation, SftpFileSystemProvider, build_summary, check_cancelled, invalid,
    map_join_error,
};
use crate::remote_exec::{RemoteCommand, ToolFlavour, parse_du_total, parse_sha256};

/// Most paths a name search returns from one server.
const MAX_SEARCH_RESULTS: usize = 5_000;
/// A copy or checksum of a very large file is allowed this long before it falls back.
const LONG_COMMAND: Duration = Duration::from_secs(6 * 60 * 60);
/// How often a running copy's destination size is read for progress.
const PROGRESS_POLL: Duration = Duration::from_secs(1);

impl SftpFileSystemProvider {
    /// The session to run commands on, only when the connection allows server-side commands.
    async fn command_session(&self, connection_id: &str) -> Option<Arc<SshSession>> {
        if !self.resolver.allows_server_commands(connection_id).await {
            return None;
        }
        let parameters = self.resolver.resolve(connection_id).await.ok()?;
        self.connections
            .session(connection_id, &parameters)
            .await
            .ok()
    }

    /// Runs `command`, returning its output only when it exited with status 0.
    async fn run_command(
        &self,
        session: &SshSession,
        command: &RemoteCommand<'_>,
        timeout: Duration,
        max_output_bytes: usize,
        cancellation: &CancellationToken,
    ) -> Option<ExecOutput> {
        let limits = ExecLimits {
            timeout,
            max_output_bytes,
        };
        session
            .exec(&command.command_line(), limits, cancellation)
            .await
            .ok()
            .filter(ExecOutput::success)
    }

    /// GNU or BSD tools, asked once per connection.
    async fn tool_flavour(
        &self,
        connection_id: &str,
        session: &SshSession,
        cancellation: &CancellationToken,
    ) -> ToolFlavour {
        if let Some(known) = self
            .flavours
            .lock()
            .expect("flavour cache lock poisoned")
            .get(connection_id)
        {
            return *known;
        }
        let flavour = match self
            .run_command(
                session,
                &RemoteCommand::Uname,
                Duration::from_secs(10),
                4096,
                cancellation,
            )
            .await
        {
            Some(output) => ToolFlavour::from_uname(&String::from_utf8_lossy(&output.stdout)),
            None => ToolFlavour::Gnu,
        };
        self.flavours
            .lock()
            .expect("flavour cache lock poisoned")
            .insert(connection_id.to_owned(), flavour);
        flavour
    }

    /// SHA-256 of a stored file, computed by the server. `None` when commands are not allowed or
    /// the server has no `sha256sum`/`shasum`.
    pub(crate) async fn server_sha256(
        &self,
        file: &Location,
        cancellation: &CancellationToken,
    ) -> Result<Option<NativeHash>, VfsError> {
        check_cancelled(cancellation)?;
        let parsed = ParsedSftpLocation::parse(file)?;
        let Some(session) = self.command_session(&parsed.connection_id).await else {
            return Ok(None);
        };
        let flavour = self
            .tool_flavour(&parsed.connection_id, &session, cancellation)
            .await;
        let output = self
            .run_command(
                &session,
                &RemoteCommand::Sha256 {
                    flavour,
                    path: &parsed.remote_path,
                },
                LONG_COMMAND,
                4096,
                cancellation,
            )
            .await;
        check_cancelled(cancellation)?;
        Ok(output
            .and_then(|output| parse_sha256(&String::from_utf8_lossy(&output.stdout)))
            .and_then(|hex| decode_hex(&hex))
            .map(|value| NativeHash {
                algorithm: HashAlgorithm::Sha256,
                value,
            }))
    }

    /// Copies `source` to `temporary` on the server with `cp`, reporting the growing size of the
    /// copy through `control`. `false` when it cannot (commands not allowed, another connection,
    /// no `cp`, the command failed); a partial copy is then removed so streaming starts clean.
    pub(crate) async fn server_copy(
        &self,
        source: &EntryRef,
        temporary: &Location,
        cancellation: &CancellationToken,
        control: Option<Arc<CopyControl>>,
    ) -> Result<bool, VfsError> {
        check_cancelled(cancellation)?;
        let from = ParsedSftpLocation::parse(&source.location)?;
        let Ok(to) = ParsedSftpLocation::parse(temporary) else {
            return Ok(false);
        };
        if from.connection_id != to.connection_id {
            return Ok(false);
        }
        // `copy-data` is an SFTP request, not a command, so it needs no permission; `cp` does.
        let Ok(parameters) = self.resolver.resolve(&from.connection_id).await else {
            return Ok(false);
        };
        let Ok(session) = self
            .connections
            .session(&from.connection_id, &parameters)
            .await
        else {
            return Ok(false);
        };
        let allow_commands = self
            .resolver
            .allows_server_commands(&from.connection_id)
            .await;
        let try_copy_data = !self
            .without_copy_data
            .lock()
            .expect("copy-data cache lock poisoned")
            .contains(&from.connection_id);
        if !try_copy_data && !allow_commands {
            return Ok(false);
        }
        let run = async {
            if try_copy_data {
                match session
                    .sftp_copy_data(&from.remote_path, &to.remote_path)
                    .await
                {
                    Ok(true) => return true,
                    Ok(false) => {
                        self.without_copy_data
                            .lock()
                            .expect("copy-data cache lock poisoned")
                            .insert(from.connection_id.clone());
                    }
                    Err(_) => {}
                }
            }
            if !allow_commands {
                return false;
            }
            let flavour = self
                .tool_flavour(&from.connection_id, &session, cancellation)
                .await;
            let command = RemoteCommand::Copy {
                flavour,
                source: &from.remote_path,
                destination: &to.remote_path,
            };
            self.run_command(&session, &command, LONG_COMMAND, 64 * 1024, cancellation)
                .await
                .is_some()
        };
        tokio::pin!(run);
        let mut reported = 0_u64;
        let finished = loop {
            tokio::select! {
                done = &mut run => break done,
                () = cancellation.cancelled() => break false,
                () = tokio::time::sleep(PROGRESS_POLL) => {
                    if let Some(control) = &control
                        && let Some(size) = self.remote_size(&to).await
                    {
                        control.add_written(size.saturating_sub(reported));
                        reported = size.max(reported);
                    }
                }
            }
        };
        check_cancelled(cancellation)?;
        if !finished {
            // Whatever `cp` left behind must not be mistaken for the start of a streamed copy.
            let remote_path = to.remote_path.clone();
            let _ = self
                .with_sftp(&to.connection_id, move |sftp| {
                    let remote_path = remote_path.clone();
                    async move { sftp.remove_file(remote_path).await }
                })
                .await;
            return Ok(false);
        }
        if let (Some(control), Some(size)) = (&control, self.remote_size(&to).await) {
            control.add_written(size.saturating_sub(reported));
        }
        Ok(true)
    }

    async fn remote_size(&self, location: &ParsedSftpLocation) -> Option<u64> {
        let remote_path = location.remote_path.clone();
        self.with_sftp(&location.connection_id, move |sftp| {
            let remote_path = remote_path.clone();
            async move { sftp.metadata(remote_path).await }
        })
        .await
        .ok()
        .map(|attributes| attributes.len())
    }

    /// Turns the path lines a command printed into entries below `location` (their metadata read
    /// over SFTP), at most [`MAX_SEARCH_RESULTS`]; folders only when `files_only` is off.
    async fn entries_for_paths(
        &self,
        location: &Location,
        parsed: &ParsedSftpLocation,
        output: &[u8],
        files_only: bool,
    ) -> Result<Vec<fm_domain::EntrySummary>, VfsError> {
        let root = parsed.remote_path.trim_end_matches('/');
        let mut entries = Vec::new();
        for line in String::from_utf8_lossy(output).lines() {
            let Some(relative) = line.strip_prefix(root).map(|rest| rest.trim_matches('/')) else {
                continue;
            };
            if relative.is_empty() {
                continue;
            }
            let mut found = location.clone();
            for segment in relative.split('/') {
                found = found
                    .join(segment)
                    .map_err(|error| map_join_error(error, location))?;
            }
            let Ok(found_path) = ParsedSftpLocation::parse(&found) else {
                continue;
            };
            let remote_path = found_path.remote_path.clone();
            let Ok(attributes) = self
                .with_sftp(&parsed.connection_id, move |sftp| {
                    let remote_path = remote_path.clone();
                    async move { sftp.symlink_metadata(remote_path).await }
                })
                .await
            else {
                continue;
            };
            let Ok(name) = found.name() else { continue };
            let summary = build_summary(found, name, attributes);
            let wanted = summary.kind == EntryKind::File
                || (!files_only && summary.kind == EntryKind::Directory);
            if wanted {
                entries.push(summary);
            }
            if entries.len() >= MAX_SEARCH_RESULTS {
                break;
            }
        }
        Ok(entries)
    }

    /// Files below `location` that contain `needle`, found with `grep -rlF` on the server. `None`
    /// when commands are not allowed or `grep` fails (it also fails, with status 1, when nothing
    /// matches; that is an answer of "none", not a failure).
    pub(crate) async fn server_grep_files(
        &self,
        location: &Location,
        needle: &str,
        case_sensitive: bool,
        cancellation: &CancellationToken,
    ) -> Result<Option<DirectoryPage>, VfsError> {
        check_cancelled(cancellation)?;
        if needle.is_empty() {
            return Err(invalid(location));
        }
        let parsed = ParsedSftpLocation::parse(location)?;
        let Some(session) = self.command_session(&parsed.connection_id).await else {
            return Ok(None);
        };
        let command = RemoteCommand::GrepFiles {
            root: &parsed.remote_path,
            needle,
            ignore_case: !case_sensitive,
        };
        let limits = ExecLimits {
            timeout: Duration::from_secs(300),
            max_output_bytes: 16 * 1024 * 1024,
        };
        let output = session
            .exec(&command.command_line(), limits, cancellation)
            .await
            .ok();
        check_cancelled(cancellation)?;
        // Status 1 is "no file matched"; 2 and above (or no status) is a real failure.
        let Some(output) = output.filter(|output| matches!(output.exit_status, Some(0 | 1))) else {
            return Ok(None);
        };
        let entries = self
            .entries_for_paths(location, &parsed, &output.stdout, true)
            .await?;
        Ok(Some(DirectoryPage {
            entries,
            total_known_entries: None,
            has_more: false,
            continuation_token: None,
        }))
    }

    /// The size of everything below `location` in bytes, from `du` on the server.
    pub(crate) async fn server_du(
        &self,
        location: &Location,
        cancellation: &CancellationToken,
    ) -> Result<Option<u64>, VfsError> {
        check_cancelled(cancellation)?;
        let parsed = ParsedSftpLocation::parse(location)?;
        let Some(session) = self.command_session(&parsed.connection_id).await else {
            return Ok(None);
        };
        let output = self
            .run_command(
                &session,
                &RemoteCommand::Du {
                    root: &parsed.remote_path,
                    depth: 0,
                },
                Duration::from_secs(600),
                64 * 1024,
                cancellation,
            )
            .await;
        check_cancelled(cancellation)?;
        Ok(output
            .and_then(|output| parse_du_total(&String::from_utf8_lossy(&output.stdout)))
            .map(|kibibytes| kibibytes.saturating_mul(1024)))
    }

    /// Files and folders below `location` whose name contains `query` (any case), found with
    /// `find` on the server. `None` when commands are not allowed or `find` fails.
    pub(crate) async fn server_find_names(
        &self,
        location: &Location,
        query: &str,
        cancellation: &CancellationToken,
    ) -> Result<Option<DirectoryPage>, VfsError> {
        check_cancelled(cancellation)?;
        if query.is_empty() {
            return Err(invalid(location));
        }
        let parsed = ParsedSftpLocation::parse(location)?;
        let Some(session) = self.command_session(&parsed.connection_id).await else {
            return Ok(None);
        };
        let pattern = format!("*{}*", escape_glob(query));
        let output = self
            .run_command(
                &session,
                &RemoteCommand::FindName {
                    root: &parsed.remote_path,
                    pattern: &pattern,
                },
                Duration::from_secs(120),
                16 * 1024 * 1024,
                cancellation,
            )
            .await;
        check_cancelled(cancellation)?;
        let Some(output) = output else {
            return Ok(None);
        };
        let entries = self
            .entries_for_paths(location, &parsed, &output.stdout, false)
            .await?;
        Ok(Some(DirectoryPage {
            entries,
            total_known_entries: None,
            has_more: false,
            continuation_token: None,
        }))
    }
}

/// Backslash-escapes the characters a `find -iname` glob treats specially.
fn escape_glob(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        if matches!(character, '*' | '?' | '[' | ']' | '\\') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::escape_glob;

    #[test]
    fn glob_characters_in_a_query_are_literal() {
        assert_eq!(escape_glob("a*b?[c]\\d"), "a\\*b\\?\\[c\\]\\\\d");
        assert_eq!(escape_glob("plain"), "plain");
    }
}
