//! The media area of the application layer.

pub(crate) mod archive_summary;
pub(crate) mod audio_tags;
pub(crate) mod cancellable_requests;
pub(crate) mod certificate_preview;
pub(crate) mod comic_compression;
pub(crate) mod content_streaming;
pub(crate) mod docx_preview;
pub(crate) mod executable_preview;
pub(crate) mod favicon;
pub(crate) mod font_preview;
pub(crate) mod geo_files;
pub(crate) mod geo_transform;
pub(crate) mod geocode;
pub(crate) mod gis;
pub(crate) mod image_batch;
pub(crate) mod image_codecs;
pub(crate) mod image_metadata;
pub(crate) mod image_metadata_edit;
pub(crate) mod mail_preview;
pub(crate) mod map_tiles;
pub mod media_stream;
pub(crate) mod new_output;
pub(crate) mod pdf_edit;
pub(crate) mod pptx_preview;
pub(crate) mod preview;
pub(crate) mod rendition;
pub(crate) mod sqlite_view;
pub(crate) mod structured_view;
mod thumbnail_partial;
#[cfg(test)]
mod thumbnail_test_provider;
pub(crate) mod thumbnails;
pub(crate) mod transform_ahead;
pub(crate) mod video;
pub(crate) mod viewer_session;
pub(crate) mod viewer_warning;
