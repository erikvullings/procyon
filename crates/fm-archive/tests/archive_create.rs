//! Archive creation reports progress and stops cleanly (task 0498).

use std::sync::atomic::{AtomicU64, Ordering};

use fm_archive::{ArchiveProgress, create_7z_archive, create_zip_archive};
use fm_vfs::VfsError;
use tempfile::tempdir;
use tokio_util::sync::CancellationToken;

#[derive(Default)]
struct Totals {
    bytes: AtomicU64,
    files: AtomicU64,
    checkpoints: AtomicU64,
    /// Cancels the job once this many bytes were reported (0: never).
    cancel_after: AtomicU64,
    token: CancellationToken,
}

impl ArchiveProgress for Totals {
    fn report_bytes(&self, bytes: u64) {
        let total = self.bytes.fetch_add(bytes, Ordering::SeqCst) + bytes;
        let limit = self.cancel_after.load(Ordering::SeqCst);
        if limit > 0 && total >= limit {
            self.token.cancel();
        }
    }
    fn report_files(&self, files: u64) {
        self.files.fetch_add(files, Ordering::SeqCst);
    }
    fn checkpoint(&self) {
        self.checkpoints.fetch_add(1, Ordering::SeqCst);
    }
}

fn sources(root: &std::path::Path) -> Vec<std::path::PathBuf> {
    let folder = root.join("data");
    std::fs::create_dir_all(&folder).expect("folder");
    std::fs::write(folder.join("big.bin"), vec![7_u8; 10 * 1024 * 1024]).expect("big");
    std::fs::write(folder.join("small.txt"), b"small").expect("small");
    vec![folder]
}

#[test]
fn zip_creation_reports_every_byte_and_file() {
    let root = tempdir().expect("root");
    let sources = sources(root.path());
    let totals = Totals::default();
    let destination = root.path().join("out.zip");

    create_zip_archive(&destination, &sources, None, &totals, &totals.token).expect("create zip");

    assert_eq!(totals.bytes.load(Ordering::SeqCst), 10 * 1024 * 1024 + 5);
    assert_eq!(totals.files.load(Ordering::SeqCst), 2);
    assert!(totals.checkpoints.load(Ordering::SeqCst) > 0);
    assert!(destination.exists());
}

#[test]
fn seven_zip_creation_reports_every_byte_and_file() {
    let root = tempdir().expect("root");
    let sources = sources(root.path());
    let totals = Totals::default();
    let destination = root.path().join("out.7z");

    create_7z_archive(&destination, &sources, &totals, &totals.token).expect("create 7z");

    assert_eq!(totals.bytes.load(Ordering::SeqCst), 10 * 1024 * 1024 + 5);
    assert_eq!(totals.files.load(Ordering::SeqCst), 2);
    assert!(destination.exists());
}

#[test]
fn cancelling_mid_archive_leaves_no_partial_file() {
    for extension in ["zip", "7z"] {
        let root = tempdir().expect("root");
        let sources = sources(root.path());
        let totals = Totals::default();
        totals.cancel_after.store(4 * 1024 * 1024, Ordering::SeqCst);
        let destination = root.path().join(format!("out.{extension}"));

        let result = if extension == "zip" {
            create_zip_archive(&destination, &sources, None, &totals, &totals.token)
        } else {
            create_7z_archive(&destination, &sources, &totals, &totals.token)
        };

        assert!(matches!(result, Err(VfsError::Cancelled)), "{extension}");
        let leftovers: Vec<_> = std::fs::read_dir(root.path())
            .expect("list root")
            .map(|entry| entry.expect("entry").file_name())
            .filter(|name| name != "data")
            .collect();
        assert!(leftovers.is_empty(), "{extension}: {leftovers:?}");
        assert!(
            totals.bytes.load(Ordering::SeqCst) < 10 * 1024 * 1024,
            "{extension}: stopped before the end"
        );
    }
}
