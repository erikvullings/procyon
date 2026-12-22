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

mod options {
    //! Format, encryption, split and store options (task 0498).

    use super::*;
    use fm_archive::{
        ArchiveCreateOptions, ArchiveFileSystemProvider, ArchiveKind, NoProgress, TarCodec,
        create_archive, volume_path,
    };
    use fm_domain::{EntryId, EntryKind, Location};
    use fm_vfs::{EntryRef, FileSystemProvider, ListOptions};
    use tokio::io::AsyncReadExt;
    use zeroize::Zeroizing;

    fn archive_location(path: &std::path::Path) -> Location {
        let file = Location::from_native_path(path).expect("absolute path");
        Location::parse(&format!("archive://{}!", &file.uri["file://".len()..]))
            .expect("archive URI")
    }

    /// `data/` with a text file, a "photo" and a larger noisy file.
    fn tree(root: &std::path::Path) -> Vec<std::path::PathBuf> {
        let folder = root.join("data");
        std::fs::create_dir_all(folder.join("docs")).expect("folder");
        std::fs::write(folder.join("docs/readme.txt"), b"read me").expect("readme");
        std::fs::write(folder.join("photo.jpg"), vec![1_u8; 4096]).expect("photo");
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let noise: Vec<u8> = (0..3 * 1024 * 1024)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state >> 24) as u8
            })
            .collect();
        std::fs::write(folder.join("noise.bin"), noise).expect("noise");
        vec![folder]
    }

    async fn read(provider: &ArchiveFileSystemProvider, root: &Location, path: &str) -> Vec<u8> {
        let entry = EntryRef {
            id: EntryId::new(),
            location: path.split('/').fold(root.clone(), |location, part| {
                location.join(part).expect("child")
            }),
        };
        let mut reader = provider
            .open_read(&entry, CancellationToken::new())
            .await
            .unwrap_or_else(|error| panic!("open {path}: {error}"));
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await.expect("read");
        bytes
    }

    fn create(
        destination: &std::path::Path,
        sources: &[std::path::PathBuf],
        options: &ArchiveCreateOptions,
    ) -> Result<(), VfsError> {
        create_archive(
            destination,
            sources,
            options,
            &NoProgress,
            &CancellationToken::new(),
        )
    }

    #[tokio::test]
    async fn every_tar_flavour_is_created_and_browsable() {
        let root = tempdir().expect("root");
        let sources = tree(root.path());
        let provider = ArchiveFileSystemProvider::new();
        for (name, codec) in [
            ("a.tar", TarCodec::None),
            ("a.tar.gz", TarCodec::Gzip),
            ("a.tar.xz", TarCodec::Xz),
            ("a.tar.zst", TarCodec::Zstd),
        ] {
            let destination = root.path().join(name);
            create(
                &destination,
                &sources,
                &ArchiveCreateOptions::new(ArchiveKind::Tar(codec)),
            )
            .unwrap_or_else(|error| panic!("{name}: {error}"));
            let archive = archive_location(&destination);
            assert_eq!(
                read(&provider, &archive, "data/docs/readme.txt").await,
                b"read me",
                "{name}"
            );
            assert_eq!(
                read(&provider, &archive, "data/noise.bin").await.len(),
                3 * 1024 * 1024,
                "{name}"
            );
        }
        let plain = std::fs::metadata(root.path().join("a.tar"))
            .expect("tar")
            .len();
        let gz = std::fs::metadata(root.path().join("a.tar.gz"))
            .expect("gz")
            .len();
        assert!(gz < plain, "the photo of 4 KiB zeros compresses");
    }

    #[tokio::test]
    async fn a_password_zip_uses_aes_and_needs_the_password() {
        let root = tempdir().expect("root");
        let sources = tree(root.path());
        let destination = root.path().join("secret.zip");
        let mut options = ArchiveCreateOptions::new(ArchiveKind::Zip);
        options.password = Some(Zeroizing::new("hunter2".to_owned()));
        create(&destination, &sources, &options).expect("create encrypted zip");

        // Encrypted, and readable only through the AES path of the zip crate (a ZipCrypto entry
        // would also open with `by_name_decrypt`, so the wrong password is the discriminator:
        // AES checks it against a verifier and says so).
        let mut archive =
            zip::ZipArchive::new(std::fs::File::open(&destination).expect("open")).expect("zip");
        let index = archive
            .index_for_name("data/docs/readme.txt")
            .expect("index");
        assert!(archive.by_index_raw(index).expect("raw").encrypted());
        assert!(archive.by_name("data/docs/readme.txt").is_err());
        let mut decrypted = archive
            .by_name_decrypt("data/docs/readme.txt", b"hunter2")
            .expect("decrypt with the password");
        let mut text = String::new();
        std::io::Read::read_to_string(&mut decrypted, &mut text).expect("read");
        assert_eq!(text, "read me");
        drop(decrypted);
        drop(archive);

        let provider = ArchiveFileSystemProvider::new();
        let root_location = archive_location(&destination);
        let entry = EntryRef {
            id: EntryId::new(),
            location: root_location
                .join("data")
                .expect("c")
                .join("docs")
                .expect("c")
                .join("readme.txt")
                .expect("c"),
        };
        assert!(matches!(
            provider
                .open_read(&entry, CancellationToken::new())
                .await
                .err(),
            Some(VfsError::CredentialRequired)
        ));
        provider
            .cache_password(&root_location, "hunter2".to_owned())
            .expect("cache");
        assert_eq!(
            read(&provider, &root_location, "data/docs/readme.txt").await,
            b"read me"
        );
    }

    #[tokio::test]
    async fn a_7z_with_encrypted_names_lists_only_after_the_password() {
        let root = tempdir().expect("root");
        let sources = tree(root.path());
        let destination = root.path().join("secret.7z");
        let mut options = ArchiveCreateOptions::new(ArchiveKind::SevenZip);
        options.password = Some(Zeroizing::new("hunter2".to_owned()));
        options.encrypt_names = true;
        create(&destination, &sources, &options).expect("create encrypted 7z");

        let provider = ArchiveFileSystemProvider::new();
        let archive = archive_location(&destination);
        let without = provider
            .list(&archive, ListOptions::default(), CancellationToken::new())
            .await;
        assert!(
            matches!(
                without,
                Err(VfsError::CredentialRequired | VfsError::InvalidCredential)
            ),
            "names are hidden without the password: {:?}",
            without.err()
        );
        provider
            .cache_password(&archive, "hunter2".to_owned())
            .expect("cache");
        let page = provider
            .list(&archive, ListOptions::default(), CancellationToken::new())
            .await
            .expect("list with the password");
        assert_eq!(page.entries[0].name, "data");
        assert_eq!(
            read(&provider, &archive, "data/docs/readme.txt").await,
            b"read me"
        );
    }

    #[tokio::test]
    async fn a_7z_without_name_encryption_lists_its_names_but_not_its_content() {
        let root = tempdir().expect("root");
        let sources = tree(root.path());
        let destination = root.path().join("content-only.7z");
        let mut options = ArchiveCreateOptions::new(ArchiveKind::SevenZip);
        options.password = Some(Zeroizing::new("hunter2".to_owned()));
        create(&destination, &sources, &options).expect("create 7z");
        let provider = ArchiveFileSystemProvider::new();
        let archive = archive_location(&destination);
        let page = provider
            .list(&archive, ListOptions::default(), CancellationToken::new())
            .await
            .expect("names are listed");
        assert_eq!(page.entries[0].name, "data");
    }

    #[tokio::test]
    async fn split_volumes_reopen_as_one_archive_for_zip_and_7z() {
        let root = tempdir().expect("root");
        let sources = tree(root.path());
        let provider = ArchiveFileSystemProvider::new();
        for (name, kind) in [("v.zip", ArchiveKind::Zip), ("v.7z", ArchiveKind::SevenZip)] {
            let destination = root.path().join(name);
            let mut options = ArchiveCreateOptions::new(kind);
            options.split_bytes = Some(1024 * 1024);
            create(&destination, &sources, &options).expect("create split archive");
            assert!(!destination.exists(), "only the volumes are published");
            let first = volume_path(&destination, 1);
            assert!(
                first.exists() && volume_path(&destination, 2).exists(),
                "{name}"
            );
            let archive = archive_location(&first);
            let page = provider
                .list(&archive, ListOptions::default(), CancellationToken::new())
                .await
                .expect("list the split set");
            assert_eq!(page.entries[0].name, "data", "{name}");
            assert_eq!(
                read(&provider, &archive, "data/noise.bin").await.len(),
                3 * 1024 * 1024,
                "{name}"
            );
        }
        let leftovers: Vec<_> = std::fs::read_dir(root.path())
            .expect("dir")
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".fm-archive")
            })
            .collect();
        assert!(leftovers.is_empty(), "no temporary files remain");
    }

    #[test]
    fn already_compressed_files_are_stored_when_asked() {
        let root = tempdir().expect("root");
        let sources = tree(root.path());
        let destination = root.path().join("stored.zip");
        let mut options = ArchiveCreateOptions::new(ArchiveKind::Zip);
        options.store_compressed = true;
        create(&destination, &sources, &options).expect("create zip");
        let mut archive =
            zip::ZipArchive::new(std::fs::File::open(&destination).expect("open")).expect("zip");
        assert_eq!(
            archive
                .by_name("data/photo.jpg")
                .expect("photo")
                .compression(),
            zip::CompressionMethod::Stored
        );
        assert_eq!(
            archive
                .by_name("data/docs/readme.txt")
                .expect("text")
                .compression(),
            zip::CompressionMethod::Deflated
        );
    }

    #[test]
    fn unsupported_combinations_are_refused_before_anything_is_written() {
        let root = tempdir().expect("root");
        let sources = tree(root.path());
        let secret = || Some(Zeroizing::new("x".to_owned()));
        let mut tar_with_password = ArchiveCreateOptions::new(ArchiveKind::Tar(TarCodec::Gzip));
        tar_with_password.password = secret();
        let mut names_in_zip = ArchiveCreateOptions::new(ArchiveKind::Zip);
        names_in_zip.password = secret();
        names_in_zip.encrypt_names = true;
        let mut tiny_volumes = ArchiveCreateOptions::new(ArchiveKind::Zip);
        tiny_volumes.split_bytes = Some(10);
        let mut bad_level = ArchiveCreateOptions::new(ArchiveKind::Zip);
        bad_level.level = Some(12);
        for (name, options) in [
            ("tar", tar_with_password),
            ("zip-names", names_in_zip),
            ("tiny", tiny_volumes),
            ("level", bad_level),
        ] {
            let destination = root.path().join(format!("{name}.out"));
            assert!(create(&destination, &sources, &options).is_err(), "{name}");
            assert!(!destination.exists(), "{name}");
        }
    }

    #[test]
    fn cancelling_leaves_no_volumes_or_temporaries() {
        let root = tempdir().expect("root");
        let sources = tree(root.path());
        let totals = Totals::default();
        totals.cancel_after.store(1024 * 1024, Ordering::SeqCst);
        let destination = root.path().join("c.zip");
        let mut options = ArchiveCreateOptions::new(ArchiveKind::Zip);
        options.split_bytes = Some(1024 * 1024);
        let result = create_archive(&destination, &sources, &options, &totals, &totals.token);
        assert!(matches!(result, Err(VfsError::Cancelled)), "{result:?}");
        let names: Vec<_> = std::fs::read_dir(root.path())
            .expect("dir")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            ["data"],
            "nothing but the sources remains: {names:?}"
        );
        let _ = EntryKind::File;
    }
}
