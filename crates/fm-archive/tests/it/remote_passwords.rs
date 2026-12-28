//! Passwords, nested archives, reused decoding and cancel for archives on another provider
//! (task 0499).

use std::{
    io::Write,
    path::Path,
    sync::{Arc, Mutex, OnceLock, Weak},
};

use fm_archive::{ArchiveFileSystemProvider, RemoteArchiveSource, remote_archive_root};
use fm_domain::{EntryId, Location};
use fm_vfs::{EntryRef, FileSystemProvider, ListOptions, VfsError};
use fm_vfs_local::LocalFileSystemProvider;
use tempfile::tempdir;
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

fn provider() -> ArchiveFileSystemProvider {
    ArchiveFileSystemProvider::new().with_remote_source(RemoteArchiveSource::new(|_| {
        Ok(Arc::new(LocalFileSystemProvider))
    }))
}

fn root_of(path: &Path) -> Location {
    remote_archive_root(&Location::from_native_path(path).expect("location"))
}

fn at(root: &Location, inner: &str) -> Location {
    Location::new(root.provider_id.clone(), format!("{}{inner}", root.uri))
}

fn entry(location: Location) -> EntryRef {
    EntryRef {
        id: EntryId::new(),
        location,
    }
}

fn noise(length: usize) -> Vec<u8> {
    let mut state = 1_u32;
    (0..length)
        .map(|_| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 16) as u8
        })
        .collect()
}

async fn names(
    provider: &ArchiveFileSystemProvider,
    location: &Location,
) -> Result<Vec<String>, VfsError> {
    let page = provider
        .list(
            location,
            ListOptions {
                page_size: 100,
                continuation_token: None,
            },
            CancellationToken::new(),
        )
        .await?;
    Ok(page.entries.into_iter().map(|entry| entry.name).collect())
}

async fn read(
    provider: &ArchiveFileSystemProvider,
    location: Location,
    offset: u64,
) -> Result<Vec<u8>, VfsError> {
    let mut stream = provider
        .read_range(&entry(location), offset, None, CancellationToken::new())
        .await?;
    let mut bytes = Vec::new();
    stream
        .read_to_end(&mut bytes)
        .await
        .map_err(|error| VfsError::Io {
            message: error.to_string(),
        })?;
    Ok(bytes)
}

/// Asks for the password, rejects a wrong one and then reads.
async fn assert_password_flow(path: &Path, hides_names: bool) {
    let provider = provider();
    let root = root_of(path);
    let secret = at(&root, "secret.txt");
    if hides_names {
        assert!(matches!(
            names(&provider, &root).await,
            Err(VfsError::CredentialRequired)
        ));
    } else {
        assert_eq!(names(&provider, &root).await.expect("list"), ["secret.txt"]);
        assert!(matches!(
            read(&provider, secret.clone(), 0).await,
            Err(VfsError::CredentialRequired)
        ));
    }
    provider
        .cache_password(&root, "wrong".into())
        .expect("cache");
    assert!(read(&provider, secret.clone(), 0).await.is_err());
    provider
        .cache_password(&root, "correct".into())
        .expect("cache");
    assert_eq!(names(&provider, &root).await.expect("list"), ["secret.txt"]);
    assert_eq!(
        read(&provider, secret, 0).await.expect("read"),
        b"classified"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_password_protected_zip_asks_and_reads() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("enc.zip");
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).expect("create"));
    writer
        .start_file(
            "secret.txt",
            zip::write::SimpleFileOptions::default()
                .with_aes_encryption(zip::AesMode::Aes256, "correct"),
        )
        .expect("start");
    writer.write_all(b"classified").expect("write");
    writer.finish().expect("finish");
    assert_password_flow(&path, false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_seven_zip_with_hidden_names_asks_and_reads() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("enc.7z");
    let mut writer = sevenz_rust2::ArchiveWriter::create(&path).expect("create");
    writer.set_content_methods(vec![
        sevenz_rust2::encoder_options::AesEncoderOptions::new("correct".into()).into(),
        sevenz_rust2::EncoderMethod::LZMA2.into(),
    ]);
    writer.set_encrypt_header(true);
    writer
        .push_archive_entry(
            sevenz_rust2::ArchiveEntry::new_file("secret.txt"),
            Some(&b"classified"[..]),
        )
        .expect("add");
    writer.finish().expect("finish");
    assert_password_flow(&path, true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rar_with_hidden_names_asks_and_reads() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("enc.rar");
    let mut builder = rars::Builder::new(rars::ArchiveVersion::Rar50)
        .password(Some(b"correct".to_vec()))
        .header_encryption(true)
        .volume_size(Some(1024 * 1024));
    builder
        .add_bytes(
            b"secret.txt".to_vec(),
            b"classified".to_vec(),
            Some(0),
            None,
        )
        .expect("add");
    let volumes = builder.build_volumes(None).expect("build");
    std::fs::write(&path, &volumes[0]).expect("write");
    assert_password_flow(&path, true).await;
}

fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, bytes) in files {
        writer
            .start_file(*name, zip::write::SimpleFileOptions::default())
            .expect("start");
        writer.write_all(bytes).expect("write");
    }
    writer.finish().expect("finish").into_inner()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_archive_inside_a_remote_archive_is_browsed() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("outer.zip");
    let inner = zip_of(&[("docs/note.txt", b"deep")]);
    std::fs::write(&path, zip_of(&[("box/inner.zip", &inner)])).expect("write");
    let provider = provider();
    let nested = at(&root_of(&path), "box/inner.zip!/");
    assert_eq!(names(&provider, &nested).await.expect("list"), ["docs"]);
    assert_eq!(
        read(&provider, at(&nested, "docs/note.txt"), 0)
            .await
            .expect("read"),
        b"deep"
    );
    assert_eq!(
        nested.parent().expect("parent").map(|found| found.uri),
        Some(at(&root_of(&path), "box").uri)
    );
}

fn tar_with(path: &Path, content: &[u8]) {
    let encoder = flate2::write::GzEncoder::new(
        std::fs::File::create(path).expect("create"),
        flate2::Compression::fast(),
    );
    let mut builder = tar::Builder::new(encoder);
    for (name, bytes) in [
        ("filler.bin", noise(8 * 1024 * 1024)),
        ("big.bin", content.to_vec()),
    ] {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, name, bytes.as_slice())
            .expect("append");
    }
    builder
        .into_inner()
        .expect("finish tar")
        .finish()
        .expect("finish gzip");
}

#[tokio::test(flavor = "multi_thread")]
async fn later_ranges_of_a_compressed_entry_come_from_one_pass() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("a.tar.gz");
    let content = noise(2 * 1024 * 1024);
    tar_with(&path, &content);
    let passes = Arc::new(Mutex::new(std::collections::HashSet::new()));
    let seen = Arc::clone(&passes);
    let provider = provider().with_scan_observer(move |_, update| {
        seen.lock().expect("passes").insert(update.scan_id);
    });
    let file = at(&root_of(&path), "big.bin");
    for offset in [1_000_000, 500_000, 0] {
        assert!(
            read(&provider, file.clone(), offset).await.expect("read")
                == content[offset as usize..],
            "offset {offset}"
        );
    }
    assert_eq!(passes.lock().expect("passes").len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_a_scan_stops_the_read() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("a.tar.gz");
    tar_with(&path, b"at the end");
    let handle: Arc<OnceLock<Weak<ArchiveFileSystemProvider>>> = Arc::default();
    let cancel = Arc::clone(&handle);
    let provider = Arc::new(provider().with_scan_observer(move |_, update| {
        if !update.done
            && let Some(provider) = cancel.get().and_then(Weak::upgrade)
        {
            assert!(provider.cancel_scan(update.scan_id));
        }
    }));
    handle.set(Arc::downgrade(&provider)).expect("set once");
    let result = read(&provider, at(&root_of(&path), "big.bin"), 0).await;
    assert!(matches!(result, Err(VfsError::Cancelled)), "{result:?}");
}
