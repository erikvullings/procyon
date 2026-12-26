//! A vault made by the official Cryptomator app, opened by this provider.

#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::sync::Arc;

use fm_domain::{EntryId, EntryKind, Location};
use fm_vfs::{EntryRef, FileSystemProvider, ListOptions};
use fm_vfs_local::LocalFileSystemProvider;
use fm_vfs_vault::VaultProvider;
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

/// Throwaway, only ever used for `tests/fixtures/official`.
const PASSPHRASE: &str = "procyon-fixture-passphrase";

/// Unlocking may touch the vault, so each run works on a copy of the fixture.
fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for child in std::fs::read_dir(from).unwrap() {
        let child = child.unwrap();
        let target = to.join(child.file_name());
        if child.file_type().unwrap().is_dir() {
            copy_tree(&child.path(), &target);
        } else {
            std::fs::copy(child.path(), target).unwrap();
        }
    }
}

async fn names(provider: &VaultProvider, at: &Location) -> Vec<(String, EntryKind, Option<u64>)> {
    let page = provider
        .list(at, ListOptions::default(), CancellationToken::new())
        .await
        .unwrap();
    let mut names: Vec<_> = page
        .entries
        .into_iter()
        // Added by Finder (`.DS_Store`, `._*`) and by the app itself.
        .filter(|entry| !entry.name.starts_with('.') && entry.name != "WELCOME.rtf")
        .map(|entry| (entry.name, entry.kind, entry.size))
        .collect();
    names.sort_by(|left, right| left.0.cmp(&right.0));
    names
}

async fn read(provider: &VaultProvider, at: &Location) -> Vec<u8> {
    let entry = EntryRef {
        id: EntryId::new(),
        location: at.clone(),
    };
    let mut content = Vec::new();
    provider
        .open_read(&entry, CancellationToken::new())
        .await
        .unwrap()
        .read_to_end(&mut content)
        .await
        .unwrap();
    content
}

#[tokio::test]
async fn a_vault_from_the_official_app_opens_with_every_name_and_byte() {
    let folder = tempfile::tempdir().unwrap();
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/official"),
        folder.path(),
    );
    let root = Location::from_native_path(&folder.path().canonicalize().unwrap()).unwrap();
    let local: Arc<dyn FileSystemProvider> = Arc::new(LocalFileSystemProvider);
    let provider = VaultProvider::new(Arc::new(move |_| Ok(local.clone())));

    let vault = provider.unlock(&root, PASSPHRASE).await.unwrap();

    let long = format!("long-{}.txt", "x".repeat(180));
    let big: Vec<u8> = b"procyon\n".repeat(12_500);
    let file = |name: &str, size| (name.to_owned(), EntryKind::File, Some(size));
    assert_eq!(
        names(&provider, &vault).await,
        [
            file("big.txt", 100_000),
            file("café.txt", 7),
            file("hello.txt", 23),
            file(&long, 5),
            ("sub".to_owned(), EntryKind::Directory, None),
        ]
    );
    let sub = vault.join("sub").unwrap();
    assert_eq!(names(&provider, &sub).await, [file("nested.txt", 7)]);
    for (at, content) in [
        (vault.join("big.txt"), big.as_slice()),
        (vault.join("café.txt"), b"accent\n"),
        (vault.join("hello.txt"), b"hello from cryptomator\n"),
        (vault.join(&long), b"long\n"),
        (sub.join("nested.txt"), b"nested\n"),
    ] {
        let at = at.unwrap();
        assert_eq!(read(&provider, &at).await, content, "{at:?}");
    }
}
