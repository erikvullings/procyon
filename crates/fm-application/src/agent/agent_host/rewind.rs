//! Undoing what the agent changed (task 0397): the checkpoints of a conversation or session
//! applied to its working folder through the VFS, so a local and an SSH folder behave alike.

use async_trait::async_trait;
use fm_domain::{EntryId, Location};
use fm_vfs::{EntryRef, ProviderRegistry, RemoveOptions, VfsError, WriteOptions};
use sendril_agent::checkpoint::{RewindFiles, RewindReport, rewind};
use tokio::io::AsyncWriteExt as _;
use tokio_util::sync::CancellationToken;

use super::ConversationLedger;
use super::edit::read_text;
use super::{FolderTools, ToolHost};

/// The working folder as a rewind sees it.
struct FolderFiles<'a> {
    providers: &'a ProviderRegistry,
    host: &'a ToolHost,
    /// The working folder, where a file the agent removed is written back.
    root: Location,
}

impl FolderFiles<'_> {
    async fn location(&self, path: &str) -> Result<fm_domain::Location, String> {
        self.host
            .document_location(self.providers, path)
            .await
            .map_err(|error| error.to_string())
    }

    /// Writes a file that is gone (one the agent removed), creating missing folders; never
    /// replaces a file. The text is written as it was, not redacted.
    async fn create(&self, path: &str, text: &str) -> Result<(), String> {
        let failed = || format!("{path} could not be written.");
        let relative = self.host.footprint_path(path)?;
        let provider = self.providers.resolve(&self.root).map_err(|_| failed())?;
        let mut parts: Vec<&str> = relative
            .split('/')
            .filter(|part| !part.is_empty())
            .collect();
        let name = parts.pop().ok_or_else(failed)?;
        let mut location = self.root.clone();
        for folder in parts {
            match provider
                .create_directory(&location, folder, CancellationToken::new())
                .await
            {
                Ok(_) | Err(VfsError::AlreadyExists { .. }) => {}
                Err(_) => return Err(failed()),
            }
            location = location.join(folder).map_err(|_| failed())?;
        }
        let destination = location.join(name).map_err(|_| failed())?;
        let mut stream = provider
            .open_write(
                &destination,
                WriteOptions {
                    overwrite: false,
                    ..Default::default()
                },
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
        // A file that is gone (the agent removed it) has no location yet: create it.
        let Ok(location) = self.location(path).await else {
            return self.create(path, text).await;
        };
        let failed = || format!("{path} could not be written.");
        let provider = self.providers.resolve(&location).map_err(|_| failed())?;
        let mut stream = provider
            .open_write(
                &location,
                WriteOptions {
                    overwrite: true,
                    ..Default::default()
                },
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

/// Undoes the changes of `key` from `turn` on in `folder`. A file edited since is a conflict and
/// nothing is written, unless `force`. `None` when the folder cannot be reached.
pub(crate) async fn rewind_changes(
    ledger: &ConversationLedger,
    providers: &ProviderRegistry,
    folder: &str,
    key: &str,
    turn: usize,
    force: bool,
) -> Option<RewindReport> {
    let root = providers.parse(folder).ok()?;
    let folder = FolderTools::open(providers, folder);
    let files = FolderFiles {
        providers,
        host: folder.host()?,
        root,
    };
    Some(rewind(&ledger.checkpoint_log(key), &files, turn, force).await)
}

#[cfg(test)]
mod tests {
    use sendril_agent::FileChange;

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
        let ledger = ConversationLedger::default();
        let log = ledger.checkpoint_log(key);
        // The agent edited a.md and created b.md in one turn.
        std::fs::write(dir.path().join("a.md"), "after").unwrap();
        std::fs::write(dir.path().join("b.md"), "new").unwrap();
        let turn = log.begin_turn("edit things");
        log.record(&FileChange::between("a.md", Some("before"), "after"));
        log.record(&FileChange::between("b.md", None, "new"));
        assert_eq!(ledger.changed_turns(key).len(), 1);

        // The person edited a.md afterwards: a conflict, nothing is touched.
        std::fs::write(dir.path().join("a.md"), "mine").unwrap();
        let report = rewind_changes(&ledger, &providers, &folder, key, turn, false)
            .await
            .unwrap();
        assert_eq!(report.conflicts.len(), 1);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("a.md")).unwrap(),
            "mine"
        );
        assert!(dir.path().join("b.md").exists());

        let report = rewind_changes(&ledger, &providers, &folder, key, turn, true)
            .await
            .unwrap();
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("a.md")).unwrap(),
            "before"
        );
        assert!(!dir.path().join("b.md").exists());
        assert!(ledger.changed_turns(key).is_empty());
    }

    #[tokio::test]
    async fn a_rewind_writes_back_a_file_the_agent_removed_and_stops_at_a_new_one() {
        let dir = tempfile::tempdir().unwrap();
        let folder = url::Url::from_directory_path(dir.path())
            .unwrap()
            .to_string();
        let providers = providers();
        let key = "rewind-delete-conversation";
        let ledger = ConversationLedger::default();
        let log = ledger.checkpoint_log(key);
        let turn = log.begin_turn("tidy up");
        // The agent removed notes/old.md (and left its folder, and a.md untouched).
        std::fs::create_dir_all(dir.path().join("notes")).unwrap();
        std::fs::write(dir.path().join("a.md"), "keep").unwrap();
        log.record(&FileChange::deletion(
            "notes/old.md",
            "exact\ntext, secret=hunter2\n",
        ));

        // Someone wrote a file at that path since: a conflict, nothing is touched.
        std::fs::write(dir.path().join("notes/old.md"), "new").unwrap();
        let report = rewind_changes(&ledger, &providers, &folder, key, turn, false)
            .await
            .unwrap();
        assert_eq!(report.conflicts.len(), 1, "{report:?}");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("notes/old.md")).unwrap(),
            "new"
        );

        std::fs::remove_file(dir.path().join("notes/old.md")).unwrap();
        let report = rewind_changes(&ledger, &providers, &folder, key, turn, false)
            .await
            .unwrap();
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(report.restored, ["notes/old.md"]);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("notes/old.md")).unwrap(),
            "exact\ntext, secret=hunter2\n",
            "restored byte for byte, not redacted"
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("a.md")).unwrap(),
            "keep"
        );

        // Even when the folder is gone too.
        let turn = log.begin_turn("remove the folder's file again");
        log.record(&FileChange::deletion("gone/dir/x.md", "x"));
        let report = rewind_changes(&ledger, &providers, &folder, key, turn, false)
            .await
            .unwrap();
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("gone/dir/x.md")).unwrap(),
            "x"
        );
    }
}
