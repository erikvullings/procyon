//! Thumbnails from the shell (`IShellItemImageFactory`), which uses the handlers installed for a
//! type: images including HEIC and RAW with their extensions, PDF, Office and video.
//!
//! Only real thumbnails are asked for, never the type's icon. Handlers are third-party code that
//! can hang, so each request runs on its own thread with a deadline, and no new one starts while
//! too many are stuck.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use fm_platform::PlatformError;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HBITMAP,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_THUMBNAILONLY,
};
use windows::core::HSTRING;

const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_WORKERS: usize = 8;
/// Largest edge accepted back from a handler.
const MAX_EDGE: i32 = 4096;

static WORKERS: AtomicUsize = AtomicUsize::new(0);

fn failed(message: impl Into<String>) -> PlatformError {
    PlatformError::Io {
        message: message.into(),
    }
}

fn timed_out(message: impl Into<String>) -> PlatformError {
    PlatformError::TimedOut {
        message: message.into(),
    }
}

/// A PNG of `path` at most `max_size` pixels on its longest side. Blocks for at most
/// [`TIMEOUT`]; call it off the async runtime.
pub(crate) fn shell_thumbnail(path: &Path, max_size: u32) -> Result<Vec<u8>, PlatformError> {
    if !path.is_file() {
        return Err(PlatformError::NotFound {
            path: path.display().to_string(),
        });
    }
    if WORKERS.fetch_add(1, Ordering::SeqCst) >= MAX_WORKERS {
        WORKERS.fetch_sub(1, Ordering::SeqCst);
        return Err(timed_out("too many thumbnail handlers are still running"));
    }
    let (sender, receiver) = mpsc::sync_channel(1);
    let path = path.to_path_buf();
    let size = i32::try_from(max_size.max(1)).map_or(MAX_EDGE, |size| size.min(MAX_EDGE));
    let spawned = std::thread::Builder::new()
        .name("shell-thumbnail".into())
        .spawn(move || {
            let result = extract(&path, size);
            WORKERS.fetch_sub(1, Ordering::SeqCst);
            // The receiver is gone when the wait already timed out.
            let _ = sender.try_send(result);
        });
    if let Err(error) = spawned {
        WORKERS.fetch_sub(1, Ordering::SeqCst);
        return Err(failed(error.to_string()));
    }
    receiver
        .recv_timeout(TIMEOUT)
        .unwrap_or_else(|_| Err(timed_out("the thumbnail handler took too long")))
}

struct Apartment(bool);

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

struct Bitmap(HBITMAP);

impl Drop for Bitmap {
    fn drop(&mut self) {
        // The result only says whether the handle was already gone.
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}

fn extract(path: &Path, size: i32) -> Result<Vec<u8>, PlatformError> {
    let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _apartment = Apartment(initialized.is_ok());
    let shell = |error: windows::core::Error| failed(error.message());
    let factory: IShellItemImageFactory = unsafe {
        SHCreateItemFromParsingName(&HSTRING::from(crate::shell_path(path).as_os_str()), None)
    }
    .map_err(shell)?;
    let bitmap = Bitmap(
        unsafe { factory.GetImage(SIZE { cx: size, cy: size }, SIIGBF_THUMBNAILONLY) }
            .map_err(shell)?,
    );
    pixels_png(&bitmap)
}

fn pixels_png(bitmap: &Bitmap) -> Result<Vec<u8>, PlatformError> {
    let mut facts = BITMAP::default();
    let read = unsafe {
        GetObjectW(
            bitmap.0.into(),
            i32::try_from(size_of::<BITMAP>()).expect("BITMAP size fits i32"),
            Some(std::ptr::from_mut(&mut facts).cast()),
        )
    };
    let (width, height) = (facts.bmWidth, facts.bmHeight);
    if read == 0 || !(1..=MAX_EDGE).contains(&width) || !(1..=MAX_EDGE).contains(&height) {
        return Err(failed("the thumbnail has no usable dimensions"));
    }
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: u32::try_from(size_of::<BITMAPINFOHEADER>()).expect("header size fits u32"),
            biWidth: width,
            // Negative: top row first.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bgra = vec![0_u8; width as usize * height as usize * 4];
    let context = unsafe { CreateCompatibleDC(None) };
    if context.is_invalid() {
        return Err(failed("no device context for the thumbnail"));
    }
    let rows = unsafe {
        GetDIBits(
            context,
            bitmap.0,
            0,
            height as u32,
            Some(bgra.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        )
    };
    let _ = unsafe { DeleteDC(context) };
    if rows == 0 {
        return Err(failed("the thumbnail pixels could not be read"));
    }
    // Many handlers return 32-bit bitmaps without an alpha channel, all zeros.
    if bgra.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0) {
        for pixel in bgra.as_chunks_mut::<4>().0 {
            pixel[3] = u8::MAX;
        }
    }
    crate::encode_png(width, height, &bgra)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_has_a_shell_thumbnail_and_an_unknown_type_has_none() {
        let folder = tempfile::tempdir().expect("folder");
        let picture = folder.path().join("picture.png");
        // A one-colour PNG made by the icon encoder.
        let bgra = [200_u8, 40, 30, 255].repeat(64 * 32);
        std::fs::write(&picture, crate::encode_png(64, 32, &bgra).expect("encode")).expect("write");
        let unknown = folder.path().join("data.fm-unknown");
        std::fs::write(&unknown, b"nothing to see").expect("write");

        let png = shell_thumbnail(&picture, 64).expect("thumbnail");

        assert!(png.starts_with(b"\x89PNG"));
        assert!(shell_thumbnail(&unknown, 64).is_err());
        assert!(shell_thumbnail(&folder.path().join("missing.png"), 64).is_err());
    }
}
