//! The operating system's own thumbnail generator (task 0501), tried first for local files of
//! the formats it adds or draws better than the pure-Rust decoders: HEIC, RAW, PSD, PDF pages,
//! Office documents and video. Its failure is never an error: the caller decodes the file itself.

use std::sync::Arc;

use fm_domain::Location;
use fm_metadata::{
    GeneratedThumbnail, ThumbnailSize, generate_image_preview, is_supported_heif_extension,
    is_supported_pdf_extension, is_supported_psd_extension, is_supported_raw_preview_extension,
    is_supported_video_extension,
};
use fm_platform::{PlatformAdapter, PlatformCapabilities, PlatformError};
use tokio::sync::OwnedSemaphorePermit;

/// Extensions only the platform can draw: Office documents and video containers or codecs the
/// bundled decoder does not read.
const PLATFORM_ONLY_EXTENSIONS: &[&str] = &[
    "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "rtf", "pages", "numbers",
    "key", "mkv", "webm", "avi", "wmv", "mpg", "mpeg", "3gp", "flv",
];

/// Whether there is no decoder of our own for `extension` (lower case).
pub(crate) fn is_platform_only_extension(extension: &str) -> bool {
    PLATFORM_ONLY_EXTENSIONS.contains(&extension)
}

fn platform_first(extension: &str) -> bool {
    // A plain TIFF is decoded here just as well, and without starting a generator.
    let raw = is_supported_raw_preview_extension(extension) && !matches!(extension, "tif" | "tiff");
    raw || is_supported_heif_extension(extension)
        || is_supported_psd_extension(extension)
        || is_supported_pdf_extension(extension)
        || is_supported_video_extension(extension)
        || is_platform_only_extension(extension)
}

/// What asking the platform came to.
pub(super) enum Platform {
    Made(GeneratedThumbnail),
    /// The file is elsewhere, the format is not one to ask about, or the platform has nothing.
    Nothing,
    /// No answer this time; whatever is drawn instead should not be kept.
    GaveUp,
}

/// The platform's thumbnail of a local file.
pub(super) async fn thumbnail(
    platform: &Arc<dyn PlatformAdapter>,
    location: &Location,
    extension: &str,
    size: ThumbnailSize,
    permit: Arc<OwnedSemaphorePermit>,
) -> Platform {
    if !platform_first(extension)
        || !platform
            .capabilities()
            .contains(PlatformCapabilities::THUMBNAILS)
    {
        return Platform::Nothing;
    }
    let Ok(path) = location.to_native_path() else {
        return Platform::Nothing;
    };
    let platform = Arc::clone(platform);
    let max_edge = size.max_dimension();
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        match platform.thumbnail(&path, max_edge) {
            // Re-encoded like every other tile: bounded in size, JPEG unless transparent.
            Ok(bytes) => {
                generate_image_preview(&bytes, max_edge).map_or(Platform::Nothing, Platform::Made)
            }
            Err(PlatformError::TimedOut { .. }) => Platform::GaveUp,
            Err(_) => Platform::Nothing,
        }
    })
    .await
    .unwrap_or(Platform::GaveUp)
}
