//! Browsing archives on OneDrive without downloading them (task 0499): listing and reading go
//! through the Graph fixture's ranged downloads.

use std::{io::Write, sync::Arc, time::Duration};

use async_trait::async_trait;
use fm_archive::{ArchiveFileSystemProvider, RemoteArchiveSource, remote_archive_root};
use fm_domain::{EntryId, Location};
use fm_vfs::{EntryRef, FileSystemProvider, ListOptions, VfsError};
use fm_vfs_onedrive::fixture::GraphFixture;
use fm_vfs_onedrive::{
    GraphConfig, OneDriveAccessToken, OneDriveConnectionResolver, OneDriveFileSystemProvider,
    RetryPolicy,
};
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

const CONNECTION_ID: &str = "11111111-1111-4111-8111-111111111111";

struct FixedResolver;

#[async_trait]
impl OneDriveConnectionResolver for FixedResolver {
    async fn resolve(&self, _connection_id: &str) -> Result<OneDriveAccessToken, VfsError> {
        Ok(OneDriveAccessToken::new("fixture-bearer-token".to_owned()))
    }
}

/// A tar.gz of noise, so that it is as large as it says.
fn archive() -> (Vec<u8>, Vec<u8>) {
    let mut state = 1_u32;
    let content: Vec<u8> = (0..2 * 1024 * 1024)
        .map(|_| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 16) as u8
        })
        .collect();
    let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut builder = tar::Builder::new(encoder);
    let mut header = tar::Header::new_gnu();
    header.set_size(content.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    builder
        .append_data(&mut header, "dir/a.bin", content.as_slice())
        .expect("append");
    let mut encoder = builder.into_inner().expect("finish tar");
    encoder.flush().expect("flush");
    (encoder.finish().expect("finish gzip"), content)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tar_gz_on_onedrive_is_listed_and_an_entry_streamed() {
    let fixture = GraphFixture::start().await;
    let (bytes, content) = archive();
    fixture.create_file("", "logs.tar.gz", &bytes).await;
    let drive: Arc<dyn FileSystemProvider> = Arc::new(OneDriveFileSystemProvider::with_config(
        Arc::new(FixedResolver),
        GraphConfig::new(
            url::Url::parse(&fixture.graph_base_url()).expect("fixture URL"),
            RetryPolicy::for_tests(Duration::from_millis(5)),
            Duration::from_millis(15),
        ),
    ));
    let provider = ArchiveFileSystemProvider::new()
        .with_remote_source(RemoteArchiveSource::new(move |_| Ok(Arc::clone(&drive))));
    let root = remote_archive_root(
        &Location::parse(&format!("onedrive://{CONNECTION_ID}/logs.tar.gz")).expect("location"),
    );

    let page = provider
        .list(
            &root,
            ListOptions {
                page_size: 100,
                continuation_token: None,
            },
            CancellationToken::new(),
        )
        .await
        .expect("list on OneDrive");
    assert_eq!(page.entries[0].name, "dir");

    let entry = EntryRef {
        id: EntryId::new(),
        location: Location::new(root.provider_id.clone(), format!("{}dir/a.bin", root.uri)),
    };
    let mut stream = provider
        .open_read(&entry, CancellationToken::new())
        .await
        .expect("open entry");
    let mut read = Vec::new();
    stream.read_to_end(&mut read).await.expect("read entry");
    assert!(read == content);
}
