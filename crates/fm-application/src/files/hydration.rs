//! "Download now" for cloud placeholders (task 0164, phase 2).
//!
//! macOS materialises an online-only File Provider item when its content is read, so requesting
//! the bytes is the only download action the OS exposes safely to another process. Keeping an item
//! downloaded or freeing its local space needs provider-private Finder actions, so they are not
//! offered. Entries that are already local are not read at all.

use fm_domain::{EntryAvailability, EntryKind, Location};
use fm_transport_dto::HydrationOutcomeDto;
use fm_vfs::{EntryRef, ProviderRegistry, VfsError};
use tokio::io::AsyncRead;
use tokio_util::sync::CancellationToken;

use crate::ApplicationError;

/// Whether a file with `availability` needs its content read to download it. `None` (not
/// reported) counts as local, so an unknown provider is never read speculatively.
#[must_use]
pub(crate) fn needs_download(availability: Option<EntryAvailability>) -> bool {
    availability == Some(EntryAvailability::OnlineOnly)
}

/// Reads `reader` to its end, discarding the bytes, and stops early when `cancellation` fires.
/// Returns the number of bytes read.
pub(crate) async fn drain_cancellable<R>(
    reader: &mut R,
    cancellation: &CancellationToken,
) -> Result<u64, VfsError>
where
    R: AsyncRead + Unpin,
{
    let mut sink = tokio::io::sink();
    tokio::select! {
        biased;
        () = cancellation.cancelled() => Err(VfsError::Cancelled),
        copied = tokio::io::copy(reader, &mut sink) => {
            copied.map_err(|error| VfsError::Io { message: error.to_string() })
        }
    }
}

/// Downloads an online-only file by reading it through its provider. Local files and entries
/// whose availability is not reported are left alone.
pub(crate) async fn hydrate(
    providers: &ProviderRegistry,
    location: &Location,
    cancellation: CancellationToken,
) -> Result<HydrationOutcomeDto, ApplicationError> {
    let provider = providers.resolve(location)?;
    let entry = EntryRef {
        id: fm_domain::EntryId::new(),
        location: location.clone(),
    };
    let summary = provider
        .inspect(&entry, cancellation.clone())
        .await
        .map_err(ApplicationError::from)?;
    if summary.kind == EntryKind::Directory {
        return Err(ApplicationError::InvalidRequest(
            "only files can be downloaded; a folder has no single content to read".to_owned(),
        ));
    }
    if !needs_download(summary.availability) {
        return Ok(HydrationOutcomeDto::AlreadyLocal);
    }
    let mut reader = provider
        .open_read(&entry, cancellation.clone())
        .await
        .map_err(ApplicationError::from)?;
    let bytes = drain_cancellable(&mut reader, &cancellation)
        .await
        .map_err(ApplicationError::from)?;
    Ok(HydrationOutcomeDto::Downloaded { bytes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_online_only_entries_are_downloaded() {
        assert!(needs_download(Some(EntryAvailability::OnlineOnly)));
        assert!(!needs_download(Some(EntryAvailability::Local)));
        assert!(!needs_download(None));
    }

    #[tokio::test]
    async fn drain_reads_every_byte_of_the_stream_and_counts_them() {
        let mut reader: &[u8] = &[7u8; 10_000];
        let bytes = drain_cancellable(&mut reader, &CancellationToken::new())
            .await
            .expect("drain completes");
        assert_eq!(bytes, 10_000);
    }

    #[tokio::test]
    async fn drain_stops_with_cancelled_when_the_token_fires_during_a_stalled_read() {
        // A stream that never yields models a placeholder still materialising.
        let (_writer, mut reader) = tokio::io::duplex(64);
        let token = CancellationToken::new();
        let canceller = token.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            canceller.cancel();
        });
        let result = drain_cancellable(&mut reader, &token).await;
        assert!(matches!(result, Err(VfsError::Cancelled)));
    }

    #[tokio::test]
    async fn drain_with_an_already_cancelled_token_reads_nothing() {
        let token = CancellationToken::new();
        token.cancel();
        let mut reader: &[u8] = &[1u8; 4];
        assert!(matches!(
            drain_cancellable(&mut reader, &token).await,
            Err(VfsError::Cancelled)
        ));
    }
}
