//! Transfer-planning capabilities (task 0108).
//!
//! [`ProviderCapabilities`] answers "can this provider type do X at all".
//! Cross-provider transfer planning needs a second, finer question: *for this
//! concrete location*, which backend does it live on, and which fast paths are
//! safe against it. A provider id is not enough — two `sftp://` locations may
//! sit on completely different hosts, and a server-side clone between them
//! would silently corrupt or fail. [`TransferCapabilities`] therefore pairs the
//! transfer-relevant capability answers with an opaque [`TransferEndpoint`]
//! that identifies the concrete connection/volume.
//!
//! Consumers must not interpret an endpoint's text; it is only ever compared
//! for equality (see [`TransferCapabilities::shares_endpoint_with`]).

use std::fmt;

use crate::ProviderCapabilities;

/// Opaque identity of the concrete backend one location lives on.
///
/// Two locations may be operated on with a provider-native, same-backend fast
/// path only when their endpoints are equal. Providers choose the text
/// (`"local"`, `"sftp:<connection-id>"`, `"ftps:<connection-id>"`, ...); it is
/// never parsed, only compared.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TransferEndpoint(String);

impl TransferEndpoint {
    /// Creates an endpoint identity from provider-chosen text.
    #[must_use]
    pub fn new(identity: impl Into<String>) -> Self {
        Self(identity.into())
    }

    /// Returns the opaque identity text, for diagnostics only.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for TransferEndpoint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// How a provider likes its bytes delivered or fetched when streaming (task 0493).
///
/// A streamed copy reads on one side while writing on the other through a bounded queue, so the
/// two round trips overlap. The chunk is how much one read or write moves; the depth is how many
/// chunks may be in flight. Memory per transfer is at most `chunk_bytes * (in_flight + 2)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StreamTuning {
    /// Preferred bytes per read or write.
    pub chunk_bytes: u32,
    /// Chunks the provider can usefully have in flight.
    pub in_flight: u8,
}

impl StreamTuning {
    /// The largest chunk a transfer uses, whatever the providers ask for.
    pub const MAX_CHUNK_BYTES: u32 = 16 * 1024 * 1024;

    /// A tuning for providers that did not say: 1 MiB, four in flight.
    pub const DEFAULT: Self = Self::new(1024 * 1024, 4);
    /// A local disk: large blocks, little depth.
    pub const LOCAL: Self = Self::new(4 * 1024 * 1024, 2);
    /// SFTP: small packets, many requests in flight.
    pub const SFTP: Self = Self::new(256 * 1024, 8);
    /// FTP and WebDAV: one request at a time per file, so larger chunks and a few of them.
    pub const HTTP_LIKE: Self = Self::new(1024 * 1024, 4);
    /// S3 multipart parts.
    pub const S3: Self = Self::new(8 * 1024 * 1024, 4);
    /// Microsoft Graph upload sessions need a multiple of 320 KiB (10 MiB is 32 of them).
    pub const ONEDRIVE: Self = Self::new(10 * 1024 * 1024, 2);

    /// A tuning of `chunk_bytes` with `in_flight` chunks (at least one of each).
    #[must_use]
    pub const fn new(chunk_bytes: u32, in_flight: u8) -> Self {
        Self {
            chunk_bytes: if chunk_bytes == 0 { 1 } else { chunk_bytes },
            in_flight: if in_flight == 0 { 1 } else { in_flight },
        }
    }

    /// What a transfer between two sides uses: the bigger chunk (a latency-bound side wants it,
    /// the other can take it) and the smaller depth (the slower side sets the pipeline), with
    /// the chunk capped at [`Self::MAX_CHUNK_BYTES`].
    #[must_use]
    pub fn combine(self, other: Self) -> Self {
        Self::new(
            self.chunk_bytes
                .max(other.chunk_bytes)
                .min(Self::MAX_CHUNK_BYTES),
            self.in_flight.min(other.in_flight),
        )
    }
}

impl Default for StreamTuning {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// What one provider location supports when it takes part in a transfer.
///
/// Every flag is a promise the provider has actually implemented, never an
/// aspiration: the operation planner picks fast paths purely from these, so an
/// over-advertised capability turns into a failed or corrupted transfer.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TransferCapabilities {
    /// Concrete backend this location lives on.
    pub endpoint: TransferEndpoint,
    /// The provider can duplicate bytes within [`Self::endpoint`] itself,
    /// without streaming them through the application.
    pub server_side_copy: bool,
    /// The provider can relocate an entry within [`Self::endpoint`] itself
    /// (a rename/`MOVE`), without copying its bytes.
    pub server_side_move: bool,
    /// Uploads should declare their size and time up front, through
    /// `FileSystemProvider::open_write_sized`: the provider then sends a large file in parts, so
    /// that no request carries all of it and a lost part is sent again alone.
    pub sized_upload: bool,
    /// An interrupted download can be continued from a byte offset rather than
    /// restarted.
    pub resumable_download: bool,
    /// Reads can start at an arbitrary offset (see
    /// [`crate::FileSystemProvider::read_range`]).
    pub random_read: bool,
    /// Writes can be placed at an arbitrary offset rather than only appended
    /// to a freshly truncated destination.
    pub random_write: bool,
    /// Chunk size and depth this location prefers when streaming (task 0493).
    pub tuning: StreamTuning,
}

impl TransferCapabilities {
    /// Derives the conservative default from a provider's static capability
    /// bits.
    ///
    /// Only capabilities with a corresponding [`ProviderCapabilities`] bit are
    /// inferred. Resumability and random writes have no such bit — nothing in
    /// the flag set implies them — so they default to `false` and a provider
    /// that genuinely supports them must say so by overriding
    /// [`crate::FileSystemProvider::transfer_capabilities`].
    #[must_use]
    pub const fn from_provider_capabilities(
        endpoint: TransferEndpoint,
        capabilities: ProviderCapabilities,
    ) -> Self {
        Self {
            endpoint,
            server_side_copy: capabilities.contains(ProviderCapabilities::SERVER_SIDE_COPY),
            server_side_move: capabilities.contains(ProviderCapabilities::MOVE),
            sized_upload: false,
            resumable_download: false,
            random_read: capabilities.contains(ProviderCapabilities::RANDOM_ACCESS),
            random_write: false,
            tuning: StreamTuning::DEFAULT,
        }
    }

    /// Reports whether both sides of a transfer sit on the same backend, the
    /// precondition for every provider-native same-backend fast path.
    #[must_use]
    pub fn shares_endpoint_with(&self, other: &Self) -> bool {
        self.endpoint == other.endpoint
    }
}
