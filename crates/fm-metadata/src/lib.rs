//! Detailed, on-demand entry metadata.
//!
//! This is the expensive metadata deliberately excluded from directory
//! listings (specification §5.2): permissions, ownership, extended attributes,
//! checksums, image dimensions and media properties.

mod audio;
mod cache;
mod embedded_thumbnail;
mod image_edit;
mod image_summary;
mod image_tags;
mod pdf;
mod pdf_partial;
mod photo;
mod photo_source;
mod raw_preview;
mod thumbnail;
mod video;
mod video_info;
mod xmp_import;
mod xmp_write;

pub use audio::{
    AudioInfo, AudioReadError, SUPPORTED_AUDIO_EXTENSIONS, is_supported_audio_extension,
    read_audio_info, read_audio_info_from_bytes, read_embedded_picture,
};
pub use cache::{ThumbnailCache, ThumbnailCacheError};
pub use embedded_thumbnail::{
    EMBEDDED_PREVIEW_PREFIX_BYTES, jpeg_with_embedded_preview_for_tests,
    thumbnail_from_embedded_preview,
};
pub use image_edit::{
    Change, EditableField, ImageEdit, ImageEditError, apply_image_edit, editable_fields,
    merge_jpeg_xmp, shift_capture_time,
};
pub use image_summary::{ImageSummary, read_image_summary};
pub use image_tags::{
    GpsPosition, ImageTag, ImageTagGroup, ImageTags, detect_format, read_image_tags,
};
pub use pdf::{
    SUPPORTED_PDF_EXTENSIONS, generate_pdf_thumbnail, generate_pdf_thumbnail_within,
    is_supported_pdf_extension,
};
pub use pdf_partial::{PartialPdfError, generate_pdf_thumbnail_from};
pub use photo::{CaptureTime, PhotoInfo, read_photo_info};
pub use photo_source::{
    CONTENT_SCORE_THRESHOLD, ContentSignals, Decision, Evidence, ExifSignals, HeaderSignals,
    PhotoSource, RULE_TABLE_VERSION, SOURCE_HEADER_BYTES, SourceClassification, SourceInputs,
    Strength, classify_source, read_source_signals, rule_names,
};
pub use raw_preview::{
    SUPPORTED_RAW_PREVIEW_EXTENSIONS, generate_raw_thumbnail, is_supported_raw_preview_extension,
    tiff_with_previews_for_tests,
};
pub use thumbnail::{
    GeneratedThumbnail, MAX_SOURCE_BYTES, SUPPORTED_IMAGE_EXTENSIONS, ThumbnailError,
    ThumbnailSize, generate_image_preview, generate_image_thumbnail,
    generate_image_thumbnail_within, is_supported_image_extension, thumbnail_content_type,
};
pub use video::{
    SUPPORTED_VIDEO_EXTENSIONS, SampledVideoFrame, VideoSamplingError, generate_video_thumbnail,
    generate_video_thumbnail_from, generate_video_thumbnail_within, is_supported_video_extension,
    sample_video_frames, sample_video_frames_cancellable,
};
pub use video_info::{VideoInfo, read_video_info};
pub use xmp_import::{
    FaceRegion, MAX_XMP_BYTES, NormalizedBox, PhotoAnnotations, RegionKind, XmpError,
    parse_embedded_xmp, parse_xmp,
};
pub use xmp_write::{
    RegionAdditions, XmpAdditions, XmpField, XmpMerge, XmpWriteError, merge_xmp, upright_image_size,
};
