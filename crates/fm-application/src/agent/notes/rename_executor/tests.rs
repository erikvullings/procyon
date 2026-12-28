use std::fs;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use fm_domain::{EntryMetadata, EntrySummary, Location, ProviderId};
use fm_vfs::{
    CopyCommitOptions, DirectoryPage, EntryRef, FileSystemProvider, ListOptions,
    ProviderCapabilities, ProviderChangeStream, ProviderReadStream, ProviderRegistry,
    ProviderWriteStream, RemoveOptions, VfsError, WriteOptions,
};
use fm_vfs_local::LocalFileSystemProvider;
use tokio_util::sync::CancellationToken;

use super::super::rename::plan_rename;
use super::super::store::NotesStore;
use super::super::store::tests::location_of;
use super::NoteRenameExecutor;

/// The local disk, refusing the listed replacements: `(file name, how many succeed first)`.
struct FailingProvider {
    inner: LocalFileSystemProvider,
    refuse: Mutex<Vec<(&'static str, u32)>>,
}

#[async_trait]
impl FileSystemProvider for FailingProvider {
    fn id(&self) -> ProviderId {
        self.inner.id()
    }
    fn schemes(&self) -> &'static [&'static str] {
        self.inner.schemes()
    }
    fn validate_location(&self, location: &Location) -> Result<(), VfsError> {
        self.inner.validate_location(location)
    }
    fn capabilities(&self) -> ProviderCapabilities {
        self.inner.capabilities()
    }
    async fn list(
        &self,
        location: &Location,
        options: ListOptions,
        cancellation: CancellationToken,
    ) -> Result<DirectoryPage, VfsError> {
        self.inner.list(location, options, cancellation).await
    }
    async fn metadata(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<EntryMetadata, VfsError> {
        self.inner.metadata(entry, cancellation).await
    }
    async fn inspect(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<EntrySummary, VfsError> {
        self.inner.inspect(entry, cancellation).await
    }
    async fn create_directory(
        &self,
        location: &Location,
        name: &str,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        self.inner
            .create_directory(location, name, cancellation)
            .await
    }
    async fn rename(
        &self,
        source: &EntryRef,
        destination: &Location,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        self.inner.rename(source, destination, cancellation).await
    }
    async fn remove(
        &self,
        entry: &EntryRef,
        options: RemoveOptions,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        self.inner.remove(entry, options, cancellation).await
    }
    async fn open_read(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        self.inner.open_read(entry, cancellation).await
    }
    async fn open_write(
        &self,
        destination: &Location,
        options: WriteOptions,
        cancellation: CancellationToken,
    ) -> Result<ProviderWriteStream, VfsError> {
        self.inner
            .open_write(destination, options, cancellation)
            .await
    }
    async fn commit_copy(
        &self,
        source: &EntryRef,
        temporary: &Location,
        destination: &Location,
        options: CopyCommitOptions,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        let name = destination.name().unwrap_or_default();
        {
            let mut refuse = self.refuse.lock().expect("refuse");
            if let Some((_, remaining)) = refuse.iter_mut().find(|(file, _)| *file == name) {
                if *remaining == 0 {
                    return Err(VfsError::Io {
                        message: "refused".into(),
                    });
                }
                *remaining -= 1;
            }
        }
        self.inner
            .commit_copy(source, temporary, destination, options, cancellation)
            .await
    }
    async fn watch(
        &self,
        location: &Location,
        cancellation: CancellationToken,
    ) -> Result<ProviderChangeStream, VfsError> {
        self.inner.watch(location, cancellation).await
    }
    async fn discard_copy(
        &self,
        temporary: &Location,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        self.inner.discard_copy(temporary, cancellation).await
    }
}

/// Renames `a.md`, linked from `b.md` and `c.md`, with the given refusals.
async fn rename_with(refuse: Vec<(&'static str, u32)>) -> (tempfile::TempDir, Result<(), String>) {
    let dir = tempfile::tempdir().expect("temp dir");
    for (name, text) in [("a.md", "a\n"), ("b.md", "[[a]]\n"), ("c.md", "[[a]]\n")] {
        fs::write(dir.path().join(name), text).expect("fixture");
    }
    let mut providers = ProviderRegistry::new();
    providers.register(Arc::new(FailingProvider {
        inner: LocalFileSystemProvider::new(),
        refuse: Mutex::new(refuse),
    }));
    let root = location_of(dir.path());
    let store = NotesStore::open(&providers, &root).await.expect("store");
    let plan = plan_rename(
        &store,
        &root.join("a.md").expect("from"),
        &root.join("z.md").expect("to"),
    )
    .await
    .expect("plan");
    let executor = NoteRenameExecutor::new(providers, plan);
    let originals = executor.originals(&store).await.expect("originals");
    let result = executor
        .apply(&store, &originals)
        .await
        .map(|_| ())
        .map_err(|error| error.to_string());
    (dir, result)
}

fn backups(dir: &tempfile::TempDir) -> Vec<String> {
    fs::read_dir(dir.path().join(".procyon-backups"))
        .expect("backups")
        .map(|entry| fs::read_to_string(entry.expect("entry").path()).expect("backup"))
        .collect()
}

#[tokio::test]
async fn a_failed_rename_that_is_fully_rolled_back_keeps_no_backups() {
    let (dir, result) = rename_with(vec![("c.md", 0)]).await;
    assert!(result.is_err());
    assert!(dir.path().join("a.md").exists());
    assert_eq!(
        fs::read_to_string(dir.path().join("b.md")).expect("b"),
        "[[a]]\n"
    );
    assert!(backups(&dir).is_empty());
}

#[tokio::test]
async fn a_failed_rollback_keeps_the_backups_and_says_where_they_are() {
    let (dir, result) = rename_with(vec![("b.md", 1), ("c.md", 0)]).await;
    let error = result.expect_err("refused");
    assert!(error.contains(".procyon-backups/"), "{error}");
    assert!(error.contains("b.md"), "{error}");
    assert_eq!(backups(&dir).len(), 2);
}
