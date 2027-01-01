//! Detailed, on-demand entry metadata.
//!
//! This is the expensive metadata deliberately excluded from directory
//! listings (specification §5.2): permissions, ownership, extended attributes,
//! checksums, image dimensions and media properties.

mod audio;
mod audio_write;
mod bmff;
mod cache;
mod certificate;
mod color;
mod embedded_thumbnail;
pub mod executable;
mod favicon;
mod font;
mod heif;
mod image_batch;
mod image_edit;
mod image_summary;
mod image_tags;
mod jpeg_lossless;
mod location_scrub;
mod mp4_guard;
mod pdf;
mod pdf_partial;
mod pdf_tools;
mod photo;
mod photo_source;
mod psd;
mod raw_preview;
mod remux;
mod rendition;
mod svg;
mod thumbnail;
mod video;
mod video_info;
mod xmp_culling;
mod xmp_import;
mod xmp_write;

pub use audio::{
    AudioInfo, AudioReadError, SUPPORTED_AUDIO_EXTENSIONS, is_supported_audio_extension,
    read_audio_info, read_audio_info_from_bytes, read_embedded_picture,
};
pub use audio_write::{
    AudioEditError, AudioTagEdit, AudioTags, TagChange, apply_audio_edit, read_audio_tags,
};
pub use cache::{ThumbnailCache, ThumbnailCacheError};
pub use certificate::{
    CertificateError, CertificateFile, CertificateInfo, CertificatePassword, read_certificates,
};
pub use embedded_thumbnail::{
    EMBEDDED_PREVIEW_PREFIX_BYTES, jpeg_with_embedded_preview_for_tests,
    thumbnail_from_embedded_preview,
};
pub use favicon::{FaviconError, FaviconFile, favicon_images};
pub use font::{FontError, FontInfo, read_font_info};
pub use heif::{
    SUPPORTED_HEIF_EXTENSIONS, generate_heif_thumbnail, heif_with_jpeg_for_tests,
    is_supported_heif_extension,
};
pub use image_batch::{
    ColorHandling, ImageBatchError, ImageCodec, ImageNote, ImagePlan, KeptField, MetadataPolicy,
    OutputFormat, Resize, ResizeTo, TransformedImage, Turn, UnalignedRotation, image_dimensions,
    transform_decoded_image_with, transform_image, transform_image_with,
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
pub use pdf_tools::{
    Compression, PageSize, PdfError, PdfSource, arrange_pages, check_picture, compress_pdf,
    delete_pages, every_n_pages, extract_pages, images_to_pdf, load_pdf, merge_pdfs,
    parse_page_ranges, rotate_pages,
};
pub use photo::{CaptureTime, PhotoInfo, read_photo_info};
pub use photo_source::{
    CONTENT_SCORE_THRESHOLD, ContentSignals, Decision, Evidence, ExifSignals, HeaderSignals,
    PhotoSource, RULE_TABLE_VERSION, SOURCE_HEADER_BYTES, SourceClassification, SourceInputs,
    Strength, classify_source, read_source_signals, rule_names,
};
pub use psd::{
    SUPPORTED_PSD_EXTENSIONS, decode_psd_composite, generate_psd_thumbnail,
    is_supported_psd_extension, psd_for_tests,
};
pub use raw_preview::{
    SUPPORTED_RAW_PREVIEW_EXTENSIONS, cr3_with_full_size_for_tests, cr3_with_preview_for_tests,
    generate_raw_thumbnail, is_supported_raw_preview_extension, tiff_with_previews_for_tests,
};
pub use remux::{
    AacStream, AudioFrames, Codec, Container, Cue, ReadLimits, RemuxError, Remuxer, SubtitleFormat,
    Track, TrackKind, subtitle_to_webvtt,
};
pub use rendition::{
    MAX_RENDITION_EDGE, RENDITION_EXTENSIONS, RenditionError, RenditionFormat, cmyk_tiff_for_tests,
    is_platform_rendition_extension, is_rendition_extension, render_picture, render_rendition,
    tiff_16_bit_for_tests,
};
pub use svg::{
    MAX_SVG_BYTES, SUPPORTED_SVG_EXTENSIONS, generate_svg_thumbnail, is_supported_svg_extension,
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
pub use xmp_culling::{
    CullingEdit, CullingProperty, CullingValues, read_culling_xmp, read_embedded_culling,
    write_culling_jpeg, write_culling_xmp,
};
pub use xmp_import::{
    FaceRegion, MAX_XMP_BYTES, NormalizedBox, PhotoAnnotations, RegionKind, XmpError,
    parse_embedded_xmp, parse_xmp,
};
pub use xmp_write::{
    RegionAdditions, XmpAdditions, XmpField, XmpMerge, XmpWriteError, merge_xmp, upright_image_size,
};
