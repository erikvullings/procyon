//! Provider-level reduced images (task 0424).
//!
//! Some remote providers can serve a downscaled copy of an image (Microsoft Graph thumbnails)
//! far cheaper than the original. A provider that can advertises
//! [`crate::ProviderCapabilities::NATIVE_PREVIEW`] and overrides
//! [`crate::FileSystemProvider::read_preview`]; every other provider is left untouched and the
//! application layer falls back to reading the bytes and downscaling them itself.

/// Largest `max_edge` a caller may request, in pixels. Larger requests are clamped, so one call
/// can never ask a provider for a near-original.
pub const MAX_PREVIEW_EDGE: u32 = 2048;

/// Default bound on the bytes of one preview. A 1280 px JPEG is typically 150-300 KB; this leaves
/// generous headroom while still refusing a runaway response.
pub const DEFAULT_PREVIEW_MAX_BYTES: u64 = 4 * 1024 * 1024;

/// What a caller wants from [`crate::FileSystemProvider::read_preview`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreviewRequest {
    /// Longest edge of the wanted image, in pixels. The provider may return a smaller image
    /// (never a larger one) and keeps the aspect ratio.
    pub max_edge: u32,
    /// Most bytes the provider may buffer for the image; a bigger response is an error.
    pub max_bytes: u64,
}

impl PreviewRequest {
    /// A request for `max_edge` pixels with the default byte bound. `max_edge` is clamped to
    /// `1..=`[`MAX_PREVIEW_EDGE`].
    #[must_use]
    pub fn new(max_edge: u32) -> Self {
        Self {
            max_edge: max_edge.clamp(1, MAX_PREVIEW_EDGE),
            max_bytes: DEFAULT_PREVIEW_MAX_BYTES,
        }
    }

    /// The same request with another byte bound.
    #[must_use]
    pub fn with_max_bytes(mut self, max_bytes: u64) -> Self {
        self.max_bytes = max_bytes;
        self
    }
}

/// A reduced image held in memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderPreview {
    /// Encoded image bytes (usually JPEG).
    pub bytes: Vec<u8>,
    /// Lower-case MIME type without parameters, always `image/*`.
    pub content_type: String,
    /// Pixel width when the provider reported it.
    pub width: Option<u32>,
    /// Pixel height when the provider reported it.
    pub height: Option<u32>,
}
