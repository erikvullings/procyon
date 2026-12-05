//! Undoing what the agent changed (task 0397): the checkpoints of a conversation or session
//! applied to its working folder through the VFS, so a local and an SSH folder behave alike.

#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "waiting for the service method and transport that expose it (task 0397)"
    )
)]

use async_trait::async_trait;
use fm_agent::{Checkpoint, RewindFiles, RewindReport, rewind};
use fm_domain::EntryId;
use fm_vfs::{EntryRef, ProviderRegistry, RemoveOptions, WriteOptions};
use tokio::io::AsyncWriteExt as _;
use tokio_util::sync::CancellationToken;

use super::edit::read_text;
use super::plan_boards::checkpoint_log;
use super::{FolderTools, ToolHost};

/// The working folder as a rewind sees it.
struct FolderFiles<'a> {
    providers: &'a ProviderRegistry,
    host: &'a ToolHost,
}

impl FolderFiles<'_> {
    async fn location(&self, path: &str) -> Result<fm_domain::Location, String> {
        self.host
            .document_location(self.providers, path)
            .await
            .map_err(|error| error.to_string())
    }
}

#[async_trait]
impl RewindFiles for FolderFiles<'_> {
    async fn read(&self, path: &str) -> Result<Option<String>, String> {
        // A file that is gone cannot be located; that is "missing", not an error.
        let Ok(location) = self.location(path).await else {
            return Ok(None);
        };
        read_text(self.providers, &location, path).await.map(Some)
    }

    async fn write(&self, path: &str, text: &str) -> Result<(), String> {
        let location = self.location(path).await?;
        let failed = || format!("{path} could not be written.");
        let provider = self.providers.resolve(&location).map_err(|_| failed())?;
        let mut stream = provider
            .open_write(
                &location,
                WriteOptions { overwrite: true },
                CancellationToken::new(),
            )
            .await
            .map_err(|_| failed())?;
        stream
            .write_all(text.as_bytes())
            .await
            .map_err(|_| failed())?;
        stream.shutdown().await.map_err(|_| failed())
    }

    async fn remove(&self, path: &str) -> Result<(), String> {
        let location = self.location(path).await?;
        let failed = || format!("{path} could not be removed.");
        let provider = self.providers.resolve(&location).map_err(|_| failed())?;
        let entry = EntryRef {
            id: EntryId::new(),
            location,
        };
        provider
            .remove(&entry, RemoveOptions::default(), CancellationToken::new())
            .await
            .map_err(|_| failed())
    }
}

/// The turns of the conversation or session `key` that changed files, oldest first.
pub(crate) fn changed_turns(key: &str) -> Vec<Checkpoint> {
    checkpoint_log(key)
        .checkpoints()
        .into_iter()
        .filter(|checkpoint| !checkpoint.files.is_empty())
        .collect()
}

/// Undoes the changes of `key` from `turn` on in `folder`. A file edited since is a conflict and
/// nothing is written, unless `force`. `None` when the folder cannot be reached.
pub(crate) async fn rewind_changes(
    providers: &ProviderRegistry,
    folder: &str,
    key: &str,
    turn: usize,
    force: bool,
) -> Option<RewindReport> {
    let folder = FolderTools::open(providers, folder);
    let files = FolderFiles {
        providers,
        host: folder.host()?,
    };
    Some(rewind(&checkpoint_log(key), &files, turn, force).await)
}

#[cfg(test)]
mod tests {
    use fm_agent::FileChange;

    use super::*;

    fn providers() -> ProviderRegistry {
        let mut providers = ProviderRegistry::new();
        providers.register(std::sync::Arc::new(
            fm_vfs_local::LocalFileSystemProvider::new(),
        ));
        providers
    }

    #[tokio::test]
    async fn a_rewind_restores_and_removes_files_in_the_folder_and_stops_at_a_later_edit() {
        let dir = tempfile::tempdir().unwrap();
        let folder = url::Url::from_directory_path(dir.path())
            .unwrap()
            .to_string();
        let providers = providers();
        let key = "rewind-test-conversation";
        let log = checkpoint_log(key);
        // The agent edited a.md and created b.md in one turn.
        std::fs::write(dir.path().join("a.md"), "after").unwrap();
        std::fs::write(dir.path().join("b.md"), "new").unwrap();
        let turn = log.begin_turn("edit things");
        log.record(&FileChange::between("a.md", Some("before"), "after"));
        log.record(&FileChange::between("b.md", None, "new"));
        assert_eq!(changed_turns(key).len(), 1);

        // The person edited a.md afterwards: a conflict, nothing is touched.
        std::fs::write(dir.path().join("a.md"), "mine").unwrap();
        let report = rewind_changes(&providers, &folder, key, turn, false)
            .await
            .unwrap();
        assert_eq!(report.conflicts.len(), 1);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("a.md")).unwrap(),
            "mine"
        );
        assert!(dir.path().join("b.md").exists());

        let report = rewind_changes(&providers, &folder, key, turn, true)
            .await
            .unwrap();
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("a.md")).unwrap(),
            "before"
        );
        assert!(!dir.path().join("b.md").exists());
        assert!(changed_turns(key).is_empty());
    }
}
