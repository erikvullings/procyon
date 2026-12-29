//! Which application segments travel with a turned JPEG, and what in them speaks of its shape.

use std::borrow::Cow;

const EXIF: &[u8] = b"Exif\0\0";
const XMP: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";

/// The multi-picture index points at pictures behind the first by their position.
pub(super) fn is_multi_picture(marker: u8, payload: &[u8]) -> bool {
    marker == 0xE2 && payload.starts_with(b"MPF\0")
}

/// The segment as the turned picture carries it, or `None` to leave it out.
pub(super) fn carried(marker: u8, payload: &[u8]) -> Option<Cow<'_, [u8]>> {
    if is_multi_picture(marker, payload) {
        return None;
    }
    // A JFIF thumbnail extension would still show the old picture.
    if marker == 0xE0 && payload.starts_with(b"JFXX\0") {
        return None;
    }
    if marker == 0xE1 && payload.starts_with(EXIF) {
        let block = crate::image_batch::scrubbed_exif(payload[EXIF.len()..].to_vec(), false)?;
        return Some(Cow::Owned([EXIF, &block].concat()));
    }
    if marker == 0xE1 && payload.starts_with(XMP) {
        return Some(upright_xmp(payload));
    }
    Some(Cow::Borrowed(payload))
}

/// Sets `tiff:Orientation` to upright, in place, as attribute or element.
fn upright_xmp(payload: &[u8]) -> Cow<'_, [u8]> {
    let mut out = Cow::Borrowed(payload);
    for prefix in [
        &b"tiff:Orientation=\""[..],
        b"tiff:Orientation='",
        b"<tiff:Orientation>",
    ] {
        let found = out.windows(prefix.len()).position(|w| w == prefix);
        if let Some(at) = found.map(|at| at + prefix.len())
            && matches!(out.get(at), Some(b'2'..=b'8'))
        {
            out.to_mut()[at] = b'1';
        }
    }
    out
}

/// Swaps the sides of the JFIF pixel density, for a transposed picture.
pub(super) fn transpose_density(marker: u8, payload: &mut [u8]) {
    if marker == 0xE0 && payload.starts_with(b"JFIF\0") && payload.len() >= 12 {
        payload.swap(8, 10);
        payload.swap(9, 11);
    }
}
