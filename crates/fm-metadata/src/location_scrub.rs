//! The places besides the EXIF block and a JPEG's XMP segment where a position hides (task 0536):
//! the XMP of WebP and TIFF files, and whatever is stored behind a JPEG (further pictures listed
//! by MPF, motion video).

use crate::image_edit::{ImageEditError, xmp_without_gps};

/// What has to go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scrub {
    /// The position only.
    Location,
    /// All text metadata.
    Everything,
}

/// A copy of `bytes` without what `scrub` covers outside the EXIF block.
pub(crate) fn scrub_hidden(
    bytes: &[u8],
    format: &str,
    scrub: Scrub,
) -> Result<Vec<u8>, ImageEditError> {
    match format {
        "JPEG" => Ok(primary_jpeg(bytes)),
        "WebP" => webp(bytes, scrub),
        "TIFF" => tiff(bytes, scrub),
        _ => Ok(bytes.to_vec()),
    }
}

/// Whether a JPEG holds anything [`scrub_hidden`] would cut off.
pub(crate) fn has_jpeg_extras(bytes: &[u8]) -> bool {
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return false;
    }
    let (mut listed, mut end) = (false, None);
    walk_jpeg(bytes, |marker, segment, after| {
        listed |= is_extra(marker, segment);
        end = after;
    });
    listed
        || end
            .and_then(|end| bytes.get(end..))
            .is_some_and(|rest| rest.iter().any(|byte| *byte != 0))
}

/// MPF lists the further pictures; extended XMP is not rewritten and may name a position.
fn is_extra(marker: u8, segment: &[u8]) -> bool {
    let payload = segment.get(4..).unwrap_or_default();
    (marker == 0xE2 && payload.starts_with(b"MPF\0"))
        || (marker == 0xE1 && payload.starts_with(b"http://ns.adobe.com/xmp/extension/"))
}

/// Calls `visit` with each segment of the first picture, with its scan data; the last argument is
/// where the picture ends, given with the end marker. Returns where it stopped understanding.
fn walk_jpeg(bytes: &[u8], mut visit: impl FnMut(u8, &[u8], Option<usize>)) -> usize {
    let mut at = 2;
    while let Some(&[0xFF, marker]) = bytes.get(at..at + 2) {
        // Fill bytes before a marker.
        if marker == 0xFF {
            at += 1;
            continue;
        }
        if marker == 0xD9 {
            visit(marker, &bytes[at..at + 2], Some(at + 2));
            return at + 2;
        }
        let mut next = if marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            at + 2
        } else {
            let Some(&[high, low]) = bytes.get(at + 2..at + 4) else {
                break;
            };
            at + 2 + usize::from(u16::from_be_bytes([high, low]))
        };
        if next > bytes.len() {
            break;
        }
        if marker == 0xDA {
            // Scan data runs up to the next marker that is neither stuffing nor a restart.
            next = bytes[next..]
                .windows(2)
                .position(|pair| pair[0] == 0xFF && !matches!(pair[1], 0 | 0xFF | 0xD0..=0xD7))
                .map_or(bytes.len(), |found| next + found);
        }
        visit(marker, &bytes[at..next], None);
        at = next;
    }
    at
}

fn primary_jpeg(bytes: &[u8]) -> Vec<u8> {
    let mut output = bytes.get(..2).unwrap_or(bytes).to_vec();
    let mut ended = false;
    let stopped = walk_jpeg(bytes, |marker, segment, after| {
        ended |= after.is_some();
        if !is_extra(marker, segment) {
            output.extend_from_slice(segment);
        }
    });
    // Without an end marker there is no telling where the picture stops.
    if !ended {
        output.extend_from_slice(bytes.get(stopped..).unwrap_or_default());
    }
    output
}

fn webp(bytes: &[u8], scrub: Scrub) -> Result<Vec<u8>, ImageEditError> {
    let damaged = || ImageEditError::Malformed("damaged WebP".into());
    let declared = bytes.get(4..8).ok_or_else(damaged)?;
    let declared = u32::from_le_bytes(declared.try_into().map_err(|_| damaged())?);
    let end = usize::try_from(declared)
        .map_or(bytes.len(), |size| size.saturating_add(8))
        .min(bytes.len());
    let mut body = b"WEBP".to_vec();
    let mut header = None;
    let mut keeps_xmp = false;
    let mut at = 12;
    while at + 8 <= end {
        let name = &bytes[at..at + 4];
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().map_err(|_| damaged())?);
        let size = usize::try_from(size).map_err(|_| damaged())?;
        let data = bytes
            .get(at + 8..(at + 8).checked_add(size).ok_or_else(damaged)?)
            .ok_or_else(damaged)?;
        at += 8 + size + size % 2;
        let data = if name == b"XMP " {
            let cleaned = match scrub {
                Scrub::Location => std::str::from_utf8(data)
                    .ok()
                    .and_then(|document| xmp_without_gps(document).ok()),
                Scrub::Everything => None,
            };
            // What cannot be rewritten goes as a whole.
            let Some(cleaned) = cleaned else { continue };
            keeps_xmp = true;
            cleaned.into_bytes()
        } else {
            data.to_vec()
        };
        if name == b"VP8X" {
            header = Some(body.len() + 8);
        }
        body.extend_from_slice(name);
        let size = u32::try_from(data.len()).map_err(|_| damaged())?;
        body.extend_from_slice(&size.to_le_bytes());
        body.extend_from_slice(&data);
        body.resize(body.len() + data.len() % 2, 0);
    }
    if !keeps_xmp && let Some(flags) = header.and_then(|at| body.get_mut(at)) {
        *flags &= !0x04;
    }
    let mut output = b"RIFF".to_vec();
    let size = u32::try_from(body.len()).map_err(|_| damaged())?;
    output.extend_from_slice(&size.to_le_bytes());
    output.extend_from_slice(&body);
    Ok(output)
}

const XMP: u16 = 700;
const IPTC: u16 = 33_723;
const PHOTOSHOP: u16 = 34_377;
const SUB_DIRECTORIES: u16 = 330;

/// Byte order aware access to a TIFF.
struct Tiff {
    bytes: Vec<u8>,
    little: bool,
}

impl Tiff {
    fn short(&self, at: usize) -> Option<u16> {
        let bytes = self.bytes.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if self.little {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        })
    }

    fn long(&self, at: usize) -> Option<usize> {
        let bytes = self.bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
        let value = if self.little {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        };
        usize::try_from(value).ok()
    }

    /// Where the value of the entry at `entry` is.
    fn value(&self, entry: usize) -> Option<std::ops::Range<usize>> {
        let size = match self.short(entry + 2)? {
            1 | 2 | 6 | 7 => 1,
            3 | 8 => 2,
            4 | 9 | 11 | 13 => 4,
            5 | 10 | 12 => 8,
            _ => return None,
        };
        let length = self.long(entry + 4)?.checked_mul(size)?;
        let at = if length > 4 {
            self.long(entry + 8)?
        } else {
            entry + 8
        };
        let range = at..at.checked_add(length)?;
        self.bytes.get(range.clone())?;
        Some(range)
    }

    /// Cleans the directory at `at`; returns the further directories it leads to.
    fn scrub(&mut self, at: usize, scrub: Scrub) -> Option<Vec<usize>> {
        let count = usize::from(self.short(at)?);
        let end = at.checked_add(2 + 12 * count)?;
        let mut further = vec![self.long(end)?];
        // From the back, so that removing an entry does not move those still to be seen.
        for index in (0..count).rev() {
            let entry = at + 2 + 12 * index;
            let tag = self.short(entry)?;
            if tag == SUB_DIRECTORIES {
                let values = self.value(entry)?;
                further.extend(values.step_by(4).filter_map(|at| self.long(at)));
                continue;
            }
            let removed = match (tag, scrub) {
                (XMP, Scrub::Location) => {
                    let value = self.value(entry)?;
                    let cleaned = std::str::from_utf8(&self.bytes[value.clone()])
                        .ok()
                        .and_then(|document| xmp_without_gps(document.trim_end_matches('\0')).ok())
                        .filter(|cleaned| cleaned.len() <= value.len());
                    match cleaned {
                        // Padded to its old length, so nothing else has to move.
                        Some(cleaned) => {
                            let target = &mut self.bytes[value];
                            target.fill(b' ');
                            target[..cleaned.len()].copy_from_slice(cleaned.as_bytes());
                            false
                        }
                        None => true,
                    }
                }
                (XMP | IPTC | PHOTOSHOP, Scrub::Everything) => true,
                _ => false,
            };
            if removed {
                let value = self.value(entry)?;
                self.bytes[value].fill(0);
                self.remove_entry(at, index)?;
            }
        }
        Some(further)
    }

    /// Takes one entry out of the directory at `at`, closing the gap.
    fn remove_entry(&mut self, at: usize, index: usize) -> Option<()> {
        let count = usize::from(self.short(at)?);
        let end = at + 2 + 12 * count + 4;
        let entry = at + 2 + 12 * index;
        self.bytes.get(..end)?;
        self.bytes.copy_within(entry + 12..end, entry);
        self.bytes[end - 12..end].fill(0);
        let count = u16::try_from(count.checked_sub(1)?).ok()?;
        let count = if self.little {
            count.to_le_bytes()
        } else {
            count.to_be_bytes()
        };
        self.bytes[at..at + 2].copy_from_slice(&count);
        Some(())
    }
}

fn tiff(bytes: &[u8], scrub: Scrub) -> Result<Vec<u8>, ImageEditError> {
    let damaged = || ImageEditError::Malformed("damaged TIFF".into());
    let little = match bytes.get(..4) {
        Some(b"II*\0") => true,
        Some(b"MM\0*") => false,
        _ => return Err(damaged()),
    };
    let mut file = Tiff {
        bytes: bytes.to_vec(),
        little,
    };
    let mut waiting = vec![file.long(4).ok_or_else(damaged)?];
    let mut seen = std::collections::BTreeSet::new();
    while let Some(at) = waiting.pop() {
        // Zero ends a chain; the rest guards against cycles.
        if at == 0 || !seen.insert(at) || seen.len() > 1_000 {
            continue;
        }
        waiting.extend(file.scrub(at, scrub).ok_or_else(damaged)?);
    }
    Ok(file.bytes)
}
