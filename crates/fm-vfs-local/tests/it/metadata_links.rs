//! Task 0494: applying metadata never writes through a symbolic link.
#![cfg(unix)]
#![expect(clippy::unwrap_used, reason = "temporary-root test setup")]

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use fm_domain::{EntryId, Location};
use fm_vfs::{EntryRef, FileSystemProvider};
use fm_vfs_local::LocalFileSystemProvider;
use tokio_util::sync::CancellationToken;

fn entry(path: &Path) -> EntryRef {
    EntryRef {
        id: EntryId::new(),
        location: Location::from_native_path(path).unwrap(),
    }
}

/// A source, and a link standing where its copy is expected, pointing at a bystander.
fn fixture() -> (tempfile::TempDir, EntryRef, EntryRef, std::path::PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let bystander = root.path().join("bystander");
    let link = root.path().join("link");
    fs::write(&source, b"source").unwrap();
    fs::write(&bystander, b"bystander").unwrap();
    fs::set_permissions(&source, fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(&bystander, fs::Permissions::from_mode(0o644)).unwrap();
    std::os::unix::fs::symlink(&bystander, &link).unwrap();
    let (source, link) = (entry(&source), entry(&link));
    (root, source, link, bystander)
}

#[tokio::test]
async fn preserving_metadata_leaves_a_link_target_alone() {
    let (_root, source, link, bystander) = fixture();
    let before = fs::metadata(&bystander).unwrap();

    let result = LocalFileSystemProvider::new()
        .preserve_metadata(&source, &link, CancellationToken::new())
        .await;

    assert!(result.is_err());
    let after = fs::metadata(&bystander).unwrap();
    assert_eq!(after.permissions().mode() & 0o777, 0o644);
    assert_eq!(after.modified().unwrap(), before.modified().unwrap());
}

#[tokio::test]
async fn setting_a_modification_time_leaves_a_link_target_alone() {
    let (_root, _source, link, bystander) = fixture();
    let before = fs::metadata(&bystander).unwrap().modified().unwrap();

    let result = LocalFileSystemProvider::new()
        .set_modified_time(&link, 1_000_000_000, CancellationToken::new())
        .await;

    assert!(result.is_err());
    assert_eq!(
        fs::metadata(&bystander).unwrap().modified().unwrap(),
        before
    );
}
