//! Thumbnails from Quick Look (`QLThumbnailGenerator`), which reads the formats the system has a
//! generator for: HEIC, AVIF, RAW, PDF pages, Office documents and video of any installed codec.
//!
//! Only real thumbnails are asked for, never the file's icon, so a format without a generator is
//! an error and the caller falls back to its own decoders.

use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use block2::RcBlock;
use fm_platform::PlatformError;
use objc2::AllocAnyThread;
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep};
use objc2_foundation::{NSDictionary, NSError, NSSize, NSString, NSURL};
use objc2_quick_look_thumbnailing::{
    QLThumbnailGenerationRequest, QLThumbnailGenerationRequestRepresentationTypes,
    QLThumbnailGenerator, QLThumbnailRepresentation,
};

/// Longest one generator may take.
const TIMEOUT: Duration = Duration::from_secs(5);

fn png_of(representation: &QLThumbnailRepresentation) -> Option<Vec<u8>> {
    let tiff = unsafe { representation.NSImage() }.TIFFRepresentation()?;
    let bitmap = NSBitmapImageRep::imageRepWithData(&tiff)?;
    let png = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }?;
    Some(png.to_vec())
}

/// A PNG of `path` at most `max_size` pixels on its longest side. Blocks for at most
/// [`TIMEOUT`]; call it off the async runtime.
pub(crate) fn quick_look_thumbnail(path: &Path, max_size: u32) -> Result<Vec<u8>, PlatformError> {
    let failed = |message: &str| PlatformError::Io {
        message: message.to_owned(),
    };
    if !path.is_file() {
        return Err(PlatformError::NotFound {
            path: path.display().to_string(),
        });
    }
    let path = path
        .to_str()
        .ok_or_else(|| failed("the path is not UTF-8"))?;
    autoreleasepool(|_| {
        let url = NSURL::fileURLWithPath(&NSString::from_str(path));
        let edge = f64::from(max_size.max(1));
        let request = unsafe {
            QLThumbnailGenerationRequest::initWithFileAtURL_size_scale_representationTypes(
                QLThumbnailGenerationRequest::alloc(),
                &url,
                NSSize::new(edge, edge),
                1.0,
                QLThumbnailGenerationRequestRepresentationTypes::Thumbnail,
            )
        };
        let (sender, receiver) = mpsc::sync_channel(1);
        let completion = RcBlock::new(
            move |representation: *mut QLThumbnailRepresentation, _error: *mut NSError| {
                // SAFETY: Quick Look passes a valid object or null for the block's duration.
                let png = unsafe { representation.as_ref() }.and_then(png_of);
                // The receiver is gone when the wait already timed out.
                let _ = sender.try_send(png);
            },
        );
        let generator = unsafe { QLThumbnailGenerator::sharedGenerator() };
        unsafe {
            generator.generateBestRepresentationForRequest_completionHandler(&request, &completion);
        }
        match receiver.recv_timeout(TIMEOUT) {
            Ok(Some(png)) => Ok(png),
            Ok(None) => Err(failed("Quick Look has no thumbnail for this file")),
            Err(_) => {
                unsafe { generator.cancelRequest(&request) };
                Err(PlatformError::TimedOut {
                    message: "Quick Look took too long".to_owned(),
                })
            }
        }
    })
}
