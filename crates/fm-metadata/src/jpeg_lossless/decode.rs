//! Reading the coefficients of a sequential or progressive Huffman JPEG (ITU-T T.81).

use std::borrow::Cow;

use super::segments;
use super::{Component, JpegError, Picture};

/// Coefficient blocks over all components: enough for 100 megapixels without chroma subsampling.
const MAX_BLOCKS: usize = 5_000_000;
/// A progressive file has about ten; thousands would only burn time.
const MAX_SCANS: usize = 128;

pub(super) const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// A Huffman table in the canonical form of annex C.
#[derive(Clone)]
struct Huffman {
    /// Largest code of each length, `-1` where there is none.
    largest: [i32; 17],
    /// Index of a length's first symbol minus its smallest code.
    offset: [i32; 17],
    symbols: Vec<u8>,
}

impl Huffman {
    fn new(counts: &[u8], symbols: &[u8]) -> Result<Self, JpegError> {
        let mut largest = [-1; 17];
        let mut offset = [0; 17];
        let (mut code, mut index) = (0_i32, 0_i32);
        for length in 1..=16 {
            let count = i32::from(*counts.get(length - 1).ok_or(JpegError::Damaged)?);
            offset[length] = index - code;
            code += count;
            index += count;
            if code > 1 << length {
                return Err(JpegError::Damaged);
            }
            if count > 0 {
                largest[length] = code - 1;
            }
            code <<= 1;
        }
        Ok(Self {
            largest,
            offset,
            symbols: symbols.to_vec(),
        })
    }
}

/// Reads the entropy coded bytes of one scan, removing the stuffing.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    byte: u8,
    left: u8,
}

impl Bits<'_> {
    fn bit(&mut self) -> Result<i32, JpegError> {
        if self.left == 0 {
            self.byte = *self.data.get(self.at).ok_or(JpegError::Damaged)?;
            self.at += 1;
            if self.byte == 0xFF {
                if self.data.get(self.at) != Some(&0) {
                    return Err(JpegError::Damaged);
                }
                self.at += 1;
            }
            self.left = 8;
        }
        self.left -= 1;
        Ok(i32::from((self.byte >> self.left) & 1))
    }

    fn take(&mut self, count: u8) -> Result<i32, JpegError> {
        let mut value = 0;
        for _ in 0..count {
            value = (value << 1) | self.bit()?;
        }
        Ok(value)
    }

    /// `count` bits as the signed value of that magnitude category.
    fn signed(&mut self, count: u8) -> Result<i32, JpegError> {
        if count == 0 {
            return Ok(0);
        }
        let value = self.take(count)?;
        Ok(if value < 1 << (count - 1) {
            value - (1 << count) + 1
        } else {
            value
        })
    }

    fn symbol(&mut self, table: &Huffman) -> Result<u8, JpegError> {
        let mut code = 0;
        for length in 1..=16 {
            code = (code << 1) | self.bit()?;
            if code <= table.largest[length] {
                return usize::try_from(code + table.offset[length])
                    .ok()
                    .and_then(|index| table.symbols.get(index))
                    .copied()
                    .ok_or(JpegError::Damaged);
            }
        }
        Err(JpegError::Damaged)
    }

    /// Steps over the restart marker between two intervals.
    fn restart(&mut self) -> Result<(), JpegError> {
        self.left = 0;
        match self.data.get(self.at..self.at + 2) {
            Some([0xFF, 0xD0..=0xD7]) => {
                self.at += 2;
                Ok(())
            }
            _ => Err(JpegError::Damaged),
        }
    }
}

/// The spectral selection and successive approximation of a scan.
#[derive(Clone, Copy)]
struct Band {
    first: usize,
    last: usize,
    /// Zero for the first pass over the band, else refining.
    high: u8,
    low: u8,
}

struct ScanComponent {
    index: usize,
    dc: usize,
    ac: usize,
}

#[derive(Default)]
struct State<'a> {
    picture: Option<Picture<'a>>,
    progressive: bool,
    quantisers: [Option<[u16; 64]>; 4],
    dc: [Option<Huffman>; 4],
    ac: [Option<Huffman>; 4],
    restart_interval: usize,
}

fn word(data: &[u8], at: usize) -> Result<usize, JpegError> {
    match data.get(at..at + 2) {
        Some(&[high, low]) => Ok(usize::from(u16::from_be_bytes([high, low]))),
        _ => Err(JpegError::Damaged),
    }
}

impl<'a> State<'a> {
    fn quantiser_tables(&mut self, mut data: &[u8]) -> Result<(), JpegError> {
        while let Some((&head, rest)) = data.split_first() {
            let wide = match head >> 4 {
                0 => false,
                1 => true,
                _ => return Err(JpegError::Damaged),
            };
            let length = if wide { 128 } else { 64 };
            let values = rest.get(..length).ok_or(JpegError::Damaged)?;
            let mut table = [0_u16; 64];
            for (zigzag, at) in ZIGZAG.into_iter().enumerate() {
                table[at] = if wide {
                    u16::from_be_bytes([values[zigzag * 2], values[zigzag * 2 + 1]])
                } else {
                    u16::from(values[zigzag])
                };
            }
            let slot = self
                .quantisers
                .get_mut(usize::from(head & 15))
                .ok_or(JpegError::Damaged)?;
            *slot = Some(table);
            data = &rest[length..];
        }
        Ok(())
    }

    fn huffman_tables(&mut self, mut data: &[u8]) -> Result<(), JpegError> {
        while let Some((&head, rest)) = data.split_first() {
            let counts = rest.get(..16).ok_or(JpegError::Damaged)?;
            let total: usize = counts.iter().map(|count| usize::from(*count)).sum();
            let symbols = rest.get(16..16 + total).ok_or(JpegError::Damaged)?;
            let table = Huffman::new(counts, symbols)?;
            let tables = match head >> 4 {
                0 => &mut self.dc,
                1 => &mut self.ac,
                _ => return Err(JpegError::Damaged),
            };
            *tables
                .get_mut(usize::from(head & 15))
                .ok_or(JpegError::Damaged)? = Some(table);
            data = &rest[16 + total..];
        }
        Ok(())
    }

    fn frame(&mut self, data: &[u8]) -> Result<(), JpegError> {
        if self.picture.is_some() || data.first() != Some(&8) {
            return Err(JpegError::Unsupported);
        }
        let height = word(data, 1)?;
        let width = word(data, 3)?;
        let count = usize::from(*data.get(5).ok_or(JpegError::Damaged)?);
        // A height of zero would be defined by a later DNL marker.
        if width == 0 || height == 0 || !(1..=4).contains(&count) {
            return Err(JpegError::Unsupported);
        }
        let descriptions = data.get(6..6 + 3 * count).ok_or(JpegError::Damaged)?;
        let mut components = Vec::with_capacity(count);
        for description in descriptions.as_chunks::<3>().0 {
            let (mut horizontal, mut vertical) = (
                usize::from(description[1] >> 4),
                usize::from(description[1] & 15),
            );
            if !(1..=4).contains(&horizontal) || !(1..=4).contains(&vertical) {
                return Err(JpegError::Damaged);
            }
            // A single component is coded block by block whatever it declares.
            if count == 1 {
                (horizontal, vertical) = (1, 1);
            }
            components.push(Component {
                id: description[0],
                horizontal,
                vertical,
                wide: 0,
                high: 0,
                table: usize::from(description[2]),
                quantiser: None,
                blocks: Vec::new(),
            });
        }
        let sampled: usize = components.iter().map(|c| c.horizontal * c.vertical).sum();
        let most_wide = components.iter().map(|c| c.horizontal).max().unwrap_or(1);
        let most_high = components.iter().map(|c| c.vertical).max().unwrap_or(1);
        // Transposed tables of sampling factors must still fit an interleaved MCU.
        if sampled > 10 {
            return Err(JpegError::Damaged);
        }
        let columns = width.div_ceil(8 * most_wide);
        let rows = height.div_ceil(8 * most_high);
        if columns * rows * sampled > MAX_BLOCKS {
            return Err(JpegError::Damaged);
        }
        for component in &mut components {
            component.wide = columns * component.horizontal;
            component.high = rows * component.vertical;
            let blocks = component.wide * component.high;
            component
                .blocks
                .try_reserve_exact(blocks)
                .map_err(|_| JpegError::Damaged)?;
            component.blocks.resize(blocks, [0; 64]);
        }
        self.picture = Some(Picture {
            width,
            height,
            components,
            kept: Vec::new(),
            dropped_pictures: false,
        });
        Ok(())
    }

    /// Decodes one scan and returns how many bytes of `data` it used.
    fn scan(&mut self, header: &[u8], data: &[u8]) -> Result<usize, JpegError> {
        let picture = self.picture.as_mut().ok_or(JpegError::Damaged)?;
        let count = usize::from(*header.first().ok_or(JpegError::Damaged)?);
        let selectors = header.get(1..1 + 2 * count).ok_or(JpegError::Damaged)?;
        let [first, last, approximation] = header
            .get(1 + 2 * count..4 + 2 * count)
            .and_then(|tail| <[u8; 3]>::try_from(tail).ok())
            .ok_or(JpegError::Damaged)?;
        let band = if self.progressive {
            Band {
                first: usize::from(first),
                last: usize::from(last),
                high: approximation >> 4,
                low: approximation & 15,
            }
        } else {
            Band {
                first: 0,
                last: 63,
                high: 0,
                low: 0,
            }
        };
        let dc_only = band.first == 0 && band.last == 0;
        if !(1..=4).contains(&count)
            || band.last > 63
            || band.first > band.last
            || band.low > 13
            || (self.progressive && !dc_only && (band.first == 0 || count != 1))
        {
            return Err(JpegError::Damaged);
        }
        let mut scanned = Vec::with_capacity(count);
        for selector in selectors.as_chunks::<2>().0 {
            let index = picture
                .components
                .iter()
                .position(|component| component.id == selector[0])
                .ok_or(JpegError::Damaged)?;
            let component = &mut picture.components[index];
            if component.quantiser.is_none() {
                component.quantiser = Some(
                    self.quantisers
                        .get(component.table)
                        .copied()
                        .flatten()
                        .ok_or(JpegError::Damaged)?,
                );
            }
            scanned.push(ScanComponent {
                index,
                dc: usize::from(selector[1] >> 4),
                ac: usize::from(selector[1] & 15),
            });
        }

        // An interleaved scan goes MCU by MCU; a single component block by block over its own
        // unpadded grid.
        let most_wide = picture
            .components
            .iter()
            .map(|c| c.horizontal)
            .max()
            .unwrap_or(1);
        let most_high = picture
            .components
            .iter()
            .map(|c| c.vertical)
            .max()
            .unwrap_or(1);
        let (columns, rows) = if count == 1 {
            let component = &picture.components[scanned[0].index];
            (
                (picture.width * component.horizontal)
                    .div_ceil(most_wide)
                    .div_ceil(8),
                (picture.height * component.vertical)
                    .div_ceil(most_high)
                    .div_ceil(8),
            )
        } else {
            (
                picture.width.div_ceil(8 * most_wide),
                picture.height.div_ceil(8 * most_high),
            )
        };

        let mut bits = Bits {
            data,
            at: 0,
            byte: 0,
            left: 0,
        };
        let mut predictions = [0_i32; 4];
        let mut run = 0_u32;
        for mcu in 0..columns * rows {
            if self.restart_interval > 0 && mcu > 0 && mcu % self.restart_interval == 0 {
                bits.restart()?;
                predictions = [0; 4];
                run = 0;
            }
            let (column, row) = (mcu % columns, mcu / columns);
            for (slot, part) in scanned.iter().enumerate() {
                let component = &mut picture.components[part.index];
                let (across, down) = if count == 1 {
                    (1, 1)
                } else {
                    (component.horizontal, component.vertical)
                };
                for y in 0..down {
                    for x in 0..across {
                        let at = (row * down + y) * component.wide + column * across + x;
                        let block = component.blocks.get_mut(at).ok_or(JpegError::Damaged)?;
                        let dc = self.dc.get(part.dc).and_then(Option::as_ref);
                        let ac = self.ac.get(part.ac).and_then(Option::as_ref);
                        if band.first == 0 {
                            if band.high == 0 {
                                dc_first(&mut bits, dc, block, &mut predictions[slot], band.low)?;
                            } else if bits.bit()? != 0 {
                                block[0] |= 1 << band.low;
                            }
                        }
                        if band.last > 0 {
                            let ac = ac.ok_or(JpegError::Damaged)?;
                            if band.high == 0 {
                                ac_first(&mut bits, ac, block, band, &mut run)?;
                            } else {
                                ac_refine(&mut bits, ac, block, band, &mut run)?;
                            }
                        }
                    }
                }
            }
        }
        Ok(bits.at)
    }
}

fn coefficient(value: i32) -> Result<i16, JpegError> {
    i16::try_from(value).map_err(|_| JpegError::Damaged)
}

fn dc_first(
    bits: &mut Bits<'_>,
    table: Option<&Huffman>,
    block: &mut [i16; 64],
    prediction: &mut i32,
    low: u8,
) -> Result<(), JpegError> {
    let category = bits.symbol(table.ok_or(JpegError::Damaged)?)?;
    if category > 15 {
        return Err(JpegError::Damaged);
    }
    *prediction = prediction.saturating_add(bits.signed(category)?);
    block[0] = coefficient(prediction.saturating_mul(1 << low))?;
    Ok(())
}

/// The first pass over a band, which for sequential files is all of the AC coefficients.
fn ac_first(
    bits: &mut Bits<'_>,
    table: &Huffman,
    block: &mut [i16; 64],
    band: Band,
    run: &mut u32,
) -> Result<(), JpegError> {
    if *run > 0 {
        *run -= 1;
        return Ok(());
    }
    let mut index = band.first.max(1);
    while index <= band.last {
        let symbol = bits.symbol(table)?;
        let (zeros, category) = (symbol >> 4, symbol & 15);
        if category != 0 {
            index += usize::from(zeros);
            if index > band.last {
                return Err(JpegError::Damaged);
            }
            block[ZIGZAG[index]] = coefficient(bits.signed(category)? * (1 << band.low))?;
        } else if zeros == 15 {
            index += 15;
        } else {
            // The end of this block's band, and of the `run` blocks after it.
            *run = (1 << zeros) - 1 + u32::try_from(bits.take(zeros)?).unwrap_or(0);
            break;
        }
        index += 1;
    }
    Ok(())
}

/// Adds the next bit to a coefficient that is already known to be non-zero.
fn refine(bits: &mut Bits<'_>, value: &mut i16, step: i16) -> Result<(), JpegError> {
    if bits.bit()? != 0 && value.unsigned_abs() & step.unsigned_abs() == 0 {
        *value = if *value > 0 {
            value.saturating_add(step)
        } else {
            value.saturating_sub(step)
        };
    }
    Ok(())
}

/// A later pass over a band (figure G.7).
fn ac_refine(
    bits: &mut Bits<'_>,
    table: &Huffman,
    block: &mut [i16; 64],
    band: Band,
    run: &mut u32,
) -> Result<(), JpegError> {
    let step = 1_i16 << band.low;
    let mut index = band.first;
    if *run == 0 {
        while index <= band.last {
            let symbol = bits.symbol(table)?;
            let (mut zeros, category) = (symbol >> 4, symbol & 15);
            let mut new = 0;
            match category {
                0 if zeros < 15 => {
                    *run = (1 << zeros) + u32::try_from(bits.take(zeros)?).unwrap_or(0);
                    break;
                }
                0 => {}
                1 => new = if bits.bit()? != 0 { step } else { -step },
                _ => return Err(JpegError::Damaged),
            }
            // Skip `zeros` coefficients that are still zero, refining the others passed over.
            while index <= band.last {
                let value = &mut block[ZIGZAG[index]];
                if *value != 0 {
                    refine(bits, value, step)?;
                } else if zeros == 0 {
                    break;
                } else {
                    zeros -= 1;
                }
                index += 1;
            }
            if new != 0 {
                if index > band.last {
                    return Err(JpegError::Damaged);
                }
                block[ZIGZAG[index]] = new;
            }
            index += 1;
        }
    }
    if *run > 0 {
        while index <= band.last {
            let value = &mut block[ZIGZAG[index]];
            if *value != 0 {
                refine(bits, value, step)?;
            }
            index += 1;
        }
        *run -= 1;
    }
    Ok(())
}

/// The next marker code and where its payload starts, skipping fill bytes.
fn marker(jpeg: &[u8], at: &mut usize) -> Result<u8, JpegError> {
    if jpeg.get(*at) != Some(&0xFF) {
        return Err(JpegError::Damaged);
    }
    while jpeg.get(*at) == Some(&0xFF) {
        *at += 1;
    }
    let code = *jpeg.get(*at).ok_or(JpegError::Damaged)?;
    *at += 1;
    Ok(code)
}

/// Where the entropy coded data starting at `from` ends: at the first marker that is neither
/// stuffing nor a restart.
fn end_of_scan(jpeg: &[u8], from: usize) -> Result<usize, JpegError> {
    let mut at = from;
    while let Some(pair) = jpeg.get(at..at + 2) {
        if pair[0] == 0xFF && !matches!(pair[1], 0x00 | 0xD0..=0xD7 | 0xFF) {
            return Ok(at);
        }
        at += 1;
    }
    Err(JpegError::Damaged)
}

pub(super) fn decode(jpeg: &[u8]) -> Result<Picture<'_>, JpegError> {
    if !jpeg.starts_with(&[0xFF, 0xD8]) {
        return Err(JpegError::Damaged);
    }
    let mut state = State::default();
    let mut kept: Vec<(u8, Cow<'_, [u8]>)> = Vec::new();
    let mut dropped = false;
    let mut scans = 0;
    let mut at = 2;
    loop {
        let code = marker(jpeg, &mut at)?;
        match code {
            0xD9 => break,
            0x01 | 0xD0..=0xD7 => continue,
            _ => {}
        }
        let length = word(jpeg, at)?.checked_sub(2).ok_or(JpegError::Damaged)?;
        let payload = jpeg
            .get(at + 2..at + 2 + length)
            .ok_or(JpegError::Damaged)?;
        at += 2 + length;
        match code {
            0xC0 | 0xC1 => state.frame(payload)?,
            0xC2 => {
                state.progressive = true;
                state.frame(payload)?;
            }
            0xC4 => state.huffman_tables(payload)?,
            0xC3 | 0xC5..=0xCF | 0xDC => return Err(JpegError::Unsupported),
            0xDB => state.quantiser_tables(payload)?,
            0xDD => state.restart_interval = word(payload, 0)?,
            0xDA => {
                scans += 1;
                if scans > MAX_SCANS {
                    return Err(JpegError::Damaged);
                }
                let data = &jpeg[at..];
                let used = state.scan(payload, data)?;
                at = end_of_scan(jpeg, at + used)?;
            }
            0xE0..=0xEF | 0xFE => match segments::carried(code, payload) {
                Some(segment) => kept.push((code, segment)),
                None => dropped |= segments::is_multi_picture(code, payload),
            },
            _ => return Err(JpegError::Unsupported),
        }
    }
    let mut picture = state.picture.ok_or(JpegError::Damaged)?;
    if picture.components.iter().any(|c| c.quantiser.is_none()) {
        return Err(JpegError::Damaged);
    }
    picture.kept = kept;
    picture.dropped_pictures = dropped || jpeg.len() > at;
    Ok(picture)
}
