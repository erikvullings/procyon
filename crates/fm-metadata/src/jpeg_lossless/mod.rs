//! Turning and mirroring a JPEG without decoding its pixels (task 0536), as `jpegtran` does: the
//! quantised DCT coefficients are moved and their signs changed, then entropy coded again with
//! Huffman tables of their own. Nothing is rounded a second time.
//!
//! Baseline, extended sequential and progressive Huffman JPEGs are read; the result is always
//! sequential. A side that gets mirrored must be a whole number of MCUs (`jpegtran -perfect`),
//! because the partial blocks at the right and bottom edges cannot move to the left or top.

mod decode;
mod encode;
mod segments;

use image::metadata::Orientation;

/// Why a JPEG was not transformed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JpegError {
    /// A coding this module does not read: arithmetic, 12-bit, lossless or hierarchical.
    Unsupported,
    /// A mirrored side is not a whole number of MCUs.
    Unaligned,
    /// Broken, truncated or larger than this module takes on.
    Damaged,
}

/// A transformed JPEG.
#[derive(Debug)]
pub(crate) struct Transformed {
    pub(crate) bytes: Vec<u8>,
    /// Further pictures behind the first (multi-picture files) were left out.
    pub(crate) dropped_pictures: bool,
}

/// The stored picture changed so that it is what `orientation` would show of the original. The
/// EXIF orientation of the result, if there is one, says upright.
pub(crate) fn transform(jpeg: &[u8], orientation: Orientation) -> Result<Transformed, JpegError> {
    let change = Change::of(orientation);
    let mut picture = decode::decode(jpeg)?;
    picture.check_aligned(change)?;
    picture.turn(change)?;
    let dropped_pictures = picture.dropped_pictures;
    Ok(Transformed {
        bytes: encode::encode(&picture, change.transpose)?,
        dropped_pictures,
    })
}

/// A transform as a transposition followed by mirroring.
#[derive(Debug, Clone, Copy)]
struct Change {
    transpose: bool,
    flip_horizontal: bool,
    flip_vertical: bool,
}

impl Change {
    fn of(orientation: Orientation) -> Self {
        let (transpose, flip_horizontal, flip_vertical) = match orientation {
            Orientation::NoTransforms => (false, false, false),
            Orientation::FlipHorizontal => (false, true, false),
            Orientation::Rotate180 => (false, true, true),
            Orientation::FlipVertical => (false, false, true),
            Orientation::Rotate90FlipH => (true, false, false),
            Orientation::Rotate90 => (true, true, false),
            Orientation::Rotate270FlipH => (true, true, true),
            Orientation::Rotate270 => (true, false, true),
        };
        Self {
            transpose,
            flip_horizontal,
            flip_vertical,
        }
    }
}

/// One colour component's quantised coefficients, block by block in natural order.
struct Component {
    id: u8,
    horizontal: usize,
    vertical: usize,
    /// Blocks per row and column, padded to whole MCUs.
    wide: usize,
    high: usize,
    table: usize,
    /// Quantiser steps in natural order, as in force when the component was first coded.
    quantiser: Option<[u16; 64]>,
    blocks: Vec<[i16; 64]>,
}

struct Picture<'a> {
    width: usize,
    height: usize,
    components: Vec<Component>,
    /// Application and comment segments, carried over.
    kept: Vec<(u8, std::borrow::Cow<'a, [u8]>)>,
    dropped_pictures: bool,
}

impl Picture<'_> {
    /// The MCU size in pixels, along each axis.
    fn mcu(&self) -> (usize, usize) {
        let horizontal = self
            .components
            .iter()
            .map(|c| c.horizontal)
            .max()
            .unwrap_or(1);
        let vertical = self
            .components
            .iter()
            .map(|c| c.vertical)
            .max()
            .unwrap_or(1);
        (8 * horizontal, 8 * vertical)
    }

    fn check_aligned(&self, change: Change) -> Result<(), JpegError> {
        let (mcu_width, mcu_height) = self.mcu();
        // The sides as they are before the transposition that are mirrored after it.
        let (width_mirrored, height_mirrored) = if change.transpose {
            (change.flip_vertical, change.flip_horizontal)
        } else {
            (change.flip_horizontal, change.flip_vertical)
        };
        if (width_mirrored && !self.width.is_multiple_of(mcu_width))
            || (height_mirrored && !self.height.is_multiple_of(mcu_height))
        {
            return Err(JpegError::Unaligned);
        }
        Ok(())
    }

    fn turn(&mut self, change: Change) -> Result<(), JpegError> {
        if change.transpose {
            std::mem::swap(&mut self.width, &mut self.height);
        }
        for component in &mut self.components {
            let (wide, high) = if change.transpose {
                (component.high, component.wide)
            } else {
                (component.wide, component.high)
            };
            let mut blocks = Vec::new();
            blocks
                .try_reserve_exact(wide * high)
                .map_err(|_| JpegError::Damaged)?;
            for y in 0..high {
                for x in 0..wide {
                    let x_from = if change.flip_horizontal {
                        wide - 1 - x
                    } else {
                        x
                    };
                    let y_from = if change.flip_vertical {
                        high - 1 - y
                    } else {
                        y
                    };
                    let at = if change.transpose {
                        x_from * component.wide + y_from
                    } else {
                        y_from * component.wide + x_from
                    };
                    let source = component.blocks.get(at).ok_or(JpegError::Damaged)?;
                    blocks.push(turn_block(source, change));
                }
            }
            component.blocks = blocks;
            component.wide = wide;
            component.high = high;
            if change.transpose {
                std::mem::swap(&mut component.horizontal, &mut component.vertical);
                if let Some(quantiser) = &mut component.quantiser {
                    *quantiser = transposed(quantiser);
                }
            }
        }
        Ok(())
    }
}

fn transposed(block: &[u16; 64]) -> [u16; 64] {
    let mut out = [0; 64];
    for (at, value) in out.iter_mut().enumerate() {
        *value = block[(at % 8) * 8 + at / 8];
    }
    out
}

/// Mirroring a block negates its odd frequencies along that axis.
fn turn_block(block: &[i16; 64], change: Change) -> [i16; 64] {
    let mut out = [0; 64];
    for (at, value) in out.iter_mut().enumerate() {
        let (u, v) = (at % 8, at / 8);
        let from = if change.transpose { u * 8 + v } else { at };
        let negate = (change.flip_horizontal && u % 2 == 1) ^ (change.flip_vertical && v % 2 == 1);
        let source = block[from];
        *value = if negate {
            source.saturating_neg()
        } else {
            source
        };
    }
    out
}

#[cfg(test)]
mod tests;
