//! The provider seen as every pane and operation sees it, over a local folder.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use fm_domain::{EntryId, EntryKind, EntrySummary, Location, ProviderId};
use fm_vfs::{
    CopyCommitOptions, EntryRef, FileSystemProvider, ListOptions, RemoveOptions, VfsError,
    WriteOptions,
};
use fm_vfs_local::LocalFileSystemProvider;
use fm_vfs_vault::{ScryptCost, VaultProvider};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

struct Fixture {
    folder: tempfile::TempDir,
    provider: VaultProvider,
    root: Location,
    vault: Location,
    recovery: String,
}

fn token() -> CancellationToken {
    CancellationToken::new()
}

fn provider() -> VaultProvider {
    let local: Arc<dyn FileSystemProvider> = Arc::new(LocalFileSystemProvider);
    VaultProvider::new(Arc::new(move |_| Ok(local.clone())))
        .with_scrypt_cost(ScryptCost { n: 16, r: 8 })
}

async fn fixture() -> Fixture {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().canonicalize().unwrap();
    let root = Location::from_native_path(&path).unwrap();
    let provider = provider();
    let recovery = provider
        .create(&root, "open sesame")
        .await
        .unwrap()
        .to_string();
    let vault = provider.unlock(&root, "open sesame").await.unwrap();
    Fixture {
        folder,
        provider,
        root,
        vault,
        recovery,
    }
}

fn entry(location: &Location) -> EntryRef {
    EntryRef {
        id: EntryId::new(),
        location: location.clone(),
    }
}

impl Fixture {
    async fn write(&self, at: &Location, content: &[u8]) {
        let mut writer = self
            .provider
            .open_write(at, WriteOptions::default(), token())
            .await
            .unwrap();
        writer.write_all(content).await.unwrap();
        writer.shutdown().await.unwrap();
    }

    async fn read(&self, at: &Location) -> Vec<u8> {
        let mut content = Vec::new();
        self.provider
            .open_read(&entry(at), token())
            .await
            .unwrap()
            .read_to_end(&mut content)
            .await
            .unwrap();
        content
    }

    async fn names(&self, at: &Location) -> Vec<(String, EntryKind, Option<u64>)> {
        let page = self
            .provider
            .list(at, ListOptions::default(), token())
            .await
            .unwrap();
        page.entries
            .into_iter()
            .map(
                |EntrySummary {
                     name, kind, size, ..
                 }| (name, kind, size),
            )
            .collect()
    }

    /// Every file name below the underlying folder.
    fn stored(&self) -> Vec<String> {
        fn walk(path: &std::path::Path, names: &mut Vec<String>) {
            for child in std::fs::read_dir(path).unwrap() {
                let child = child.unwrap().path();
                names.push(child.file_name().unwrap().to_string_lossy().into_owned());
                if child.is_dir() {
                    walk(&child, names);
                }
            }
        }
        let mut names = Vec::new();
        walk(self.folder.path(), &mut names);
        names
    }
}

fn file(name: &str, size: u64) -> (String, EntryKind, Option<u64>) {
    (name.to_owned(), EntryKind::File, Some(size))
}

#[tokio::test]
async fn files_and_folders_round_trip_and_nothing_is_readable_underneath() {
    let fixture = fixture().await;
    assert_eq!(fixture.vault.scheme().unwrap(), "vault");
    assert_eq!(fixture.vault.provider_id, ProviderId::new("vault"));
    assert!(fixture.names(&fixture.vault).await.is_empty());

    let folder = fixture
        .provider
        .create_directory(&fixture.vault, "Passport scans", token())
        .await
        .unwrap()
        .location;
    let secret: Vec<u8> = (0..100_000_u32).map(|n| (n % 251) as u8).collect();
    fixture
        .write(&folder.join("passport.pdf").unwrap(), &secret)
        .await;
    fixture
        .write(&fixture.vault.join("empty.txt").unwrap(), b"")
        .await;

    assert_eq!(
        fixture.names(&fixture.vault).await,
        [
            ("Passport scans".to_owned(), EntryKind::Directory, None),
            file("empty.txt", 0),
        ]
    );
    assert_eq!(
        fixture.names(&folder).await,
        [file("passport.pdf", 100_000)]
    );
    assert_eq!(
        fixture.read(&folder.join("passport.pdf").unwrap()).await,
        secret
    );
    assert!(
        fixture
            .stored()
            .iter()
            .all(|name| !name.contains("assport"))
    );
}

#[tokio::test]
async fn a_range_is_read_across_chunk_borders() {
    let fixture = fixture().await;
    let content: Vec<u8> = (0..200_000_u32).map(|n| (n % 253) as u8).collect();
    let at = fixture.vault.join("video.bin").unwrap();
    fixture.write(&at, &content).await;

    for (offset, length) in [
        (0, 10),
        (32_760, 20),
        (65_536, 40_000),
        (199_990, 100),
        (200_000, 5),
    ] {
        let mut read = Vec::new();
        fixture
            .provider
            .read_range(&entry(&at), offset, Some(length), token())
            .await
            .unwrap()
            .read_to_end(&mut read)
            .await
            .unwrap();
        let start = offset as usize;
        let end = content.len().min(start + length as usize);
        assert_eq!(read, content[start..end], "offset {offset}");
    }
}

#[tokio::test]
async fn long_names_are_shortened_and_still_work() {
    let fixture = fixture().await;
    let long = format!("{}.txt", "long name ".repeat(18));
    let at = fixture.vault.join(&long).unwrap();
    fixture.write(&at, b"hello").await;
    assert!(fixture.stored().iter().any(|name| name.ends_with(".c9s")));
    assert_eq!(fixture.names(&fixture.vault).await, [file(&long, 5)]);
    assert_eq!(fixture.read(&at).await, b"hello");

    let short = fixture.vault.join("short.txt").unwrap();
    fixture
        .provider
        .rename(&entry(&at), &short, token())
        .await
        .unwrap();
    assert_eq!(fixture.names(&fixture.vault).await, [file("short.txt", 5)]);
    fixture
        .provider
        .rename(&entry(&short), &at, token())
        .await
        .unwrap();
    assert_eq!(fixture.read(&at).await, b"hello");

    let folder = "folder ".repeat(30);
    let created = fixture
        .provider
        .create_directory(&fixture.vault, &folder, token())
        .await
        .unwrap()
        .location;
    fixture.write(&created.join("inside").unwrap(), b"x").await;
    assert_eq!(fixture.names(&created).await, [file("inside", 1)]);
    fixture
        .provider
        .remove(
            &entry(&created),
            RemoveOptions {
                recursive: true,
                use_trash: false,
            },
            token(),
        )
        .await
        .unwrap();
    assert_eq!(fixture.names(&fixture.vault).await, [file(&long, 5)]);
}

#[tokio::test]
async fn renaming_and_removing_keep_the_tree_consistent() {
    let fixture = fixture().await;
    let from = fixture
        .provider
        .create_directory(&fixture.vault, "from", token())
        .await
        .unwrap()
        .location;
    fixture.write(&from.join("a.txt").unwrap(), b"a").await;
    fixture
        .write(&fixture.vault.join("b.txt").unwrap(), b"b")
        .await;

    let to = fixture.vault.join("to").unwrap();
    fixture
        .provider
        .rename(&entry(&from), &to, token())
        .await
        .unwrap();
    assert_eq!(fixture.read(&to.join("a.txt").unwrap()).await, b"a");

    let occupied = fixture
        .provider
        .rename(&entry(&fixture.vault.join("b.txt").unwrap()), &to, token())
        .await;
    assert!(
        matches!(occupied, Err(VfsError::AlreadyExists { .. })),
        "{occupied:?}"
    );
    let overwrite = fixture
        .provider
        .open_write(
            &fixture.vault.join("b.txt").unwrap(),
            WriteOptions::default(),
            token(),
        )
        .await;
    assert!(matches!(
        overwrite.err(),
        Some(VfsError::AlreadyExists { .. })
    ));

    let plain = fixture
        .provider
        .remove(&entry(&to), RemoveOptions::default(), token())
        .await;
    assert!(
        plain.is_err(),
        "a folder with content needs a recursive removal"
    );
    fixture
        .provider
        .remove(
            &entry(&to),
            RemoveOptions {
                recursive: true,
                use_trash: false,
            },
            token(),
        )
        .await
        .unwrap();
    assert_eq!(fixture.names(&fixture.vault).await, [file("b.txt", 1)]);
}

#[tokio::test]
async fn a_temporary_copy_is_published_over_the_destination_or_discarded() {
    let fixture = fixture().await;
    let destination = fixture.vault.join("report.txt").unwrap();
    fixture.write(&destination, b"old").await;
    let temporary = fixture.vault.join(".report.txt.partial").unwrap();
    fixture.write(&temporary, b"new content").await;

    let kept = fixture
        .provider
        .commit_copy(
            &entry(&temporary),
            &temporary,
            &destination,
            CopyCommitOptions::default(),
            token(),
        )
        .await;
    assert!(
        matches!(kept, Err(VfsError::AlreadyExists { .. })),
        "{kept:?}"
    );
    fixture
        .provider
        .commit_copy(
            &entry(&temporary),
            &temporary,
            &destination,
            CopyCommitOptions {
                overwrite: true,
                preserve_metadata: true,
            },
            token(),
        )
        .await
        .unwrap();
    assert_eq!(
        fixture.names(&fixture.vault).await,
        [file("report.txt", 11)]
    );

    fixture.write(&temporary, b"abandoned").await;
    fixture
        .provider
        .discard_copy(&temporary, token())
        .await
        .unwrap();
    assert_eq!(
        fixture.names(&fixture.vault).await,
        [file("report.txt", 11)]
    );
}

#[tokio::test]
async fn a_locked_vault_gives_nothing_and_keeps_its_address() {
    let fixture = fixture().await;
    fixture.write(&fixture.vault.join("a").unwrap(), b"a").await;
    assert!(fixture.provider.lock(&fixture.vault));
    assert!(!fixture.provider.lock(&fixture.vault));

    let listed = fixture
        .provider
        .list(&fixture.vault, ListOptions::default(), token())
        .await;
    assert!(matches!(listed, Err(VfsError::AuthenticationFailed { .. })));
    let wrong = fixture.provider.unlock(&fixture.root, "wrong").await;
    assert!(
        matches!(wrong, Err(VfsError::AuthenticationFailed { .. })),
        "{wrong:?}"
    );
    let again = fixture
        .provider
        .unlock(&fixture.root, "open sesame")
        .await
        .unwrap();
    assert_eq!(again, fixture.vault);
}

#[tokio::test]
async fn an_idle_vault_locks_itself() {
    let fixture = fixture().await;
    let hour = std::time::Duration::from_secs(3600);
    assert!(fixture.provider.lock_idle(hour).is_empty());
    assert_eq!(
        fixture.provider.lock_idle(std::time::Duration::ZERO),
        [(fixture.vault.clone(), fixture.root.clone())]
    );
}

#[tokio::test]
async fn the_passphrase_changes_and_the_recovery_key_resets_it() {
    let fixture = fixture().await;
    fixture.write(&fixture.vault.join("a").unwrap(), b"a").await;
    let provider = &fixture.provider;

    assert!(
        provider
            .change_passphrase(&fixture.root, "wrong", "next")
            .await
            .is_err()
    );
    provider
        .change_passphrase(&fixture.root, "open sesame", "next")
        .await
        .unwrap();
    assert!(provider.unlock(&fixture.root, "open sesame").await.is_err());
    provider.unlock(&fixture.root, "next").await.unwrap();

    provider
        .reset_passphrase(&fixture.root, &fixture.recovery, "third")
        .await
        .unwrap();
    let vault = provider.unlock(&fixture.root, "third").await.unwrap();
    assert_eq!(fixture.read(&vault.join("a").unwrap()).await, b"a");

    let again = provider.create(&fixture.root, "x").await;
    assert!(again.is_err(), "an existing vault is never overwritten");
}

#[tokio::test]
async fn locking_stops_what_was_already_open() {
    let fixture = fixture().await;
    let at = fixture.vault.join("big").unwrap();
    fixture.write(&at, &[7; 100_000]).await;
    let mut reader = fixture
        .provider
        .open_read(&entry(&at), token())
        .await
        .unwrap();
    let mut first = [0; 16];
    reader.read_exact(&mut first).await.unwrap();
    let mut writer = fixture
        .provider
        .open_write(
            &fixture.vault.join("new").unwrap(),
            WriteOptions::default(),
            token(),
        )
        .await
        .unwrap();

    assert!(fixture.provider.lock(&fixture.vault));

    let mut rest = Vec::new();
    assert!(reader.read_to_end(&mut rest).await.is_err());
    let written = async {
        writer.write_all(&[7; 100_000]).await?;
        writer.shutdown().await
    };
    assert!(written.await.is_err());
}

#[tokio::test]
async fn a_folder_cannot_move_into_itself() {
    let fixture = fixture().await;
    let outer = fixture
        .provider
        .create_directory(&fixture.vault, "outer", token())
        .await
        .unwrap()
        .location;
    let moved = fixture
        .provider
        .rename(&entry(&outer), &outer.join("inner").unwrap(), token())
        .await;
    assert!(
        matches!(moved, Err(VfsError::PathTraversalName)),
        "{moved:?}"
    );
    assert_eq!(fixture.names(&fixture.vault).await.len(), 1);
}
