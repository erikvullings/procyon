//! Writing coefficients as a sequential Huffman JPEG with tables fitted to them.

use super::decode::ZIGZAG;
use super::segments::transpose_density;
use super::{Component, JpegError, Picture};

/// Which of the two table pairs a component is coded with: the first has its own, as luma has.
fn class(component: usize) -> usize {
    usize::from(component > 0)
}

/// Visits the blocks in the order of the single scan.
fn each_block<F>(picture: &Picture<'_>, mut visit: F) -> Result<(), JpegError>
where
    F: FnMut(usize, &[i16; 64]) -> Result<(), JpegError>,
{
    let interleaved = picture.components.len() > 1;
    let first: &Component = picture.components.first().ok_or(JpegError::Damaged)?;
    let (columns, rows) = if interleaved {
        (first.wide / first.horizontal, first.high / first.vertical)
    } else {
        // A lone component has no MCU padding beyond its own blocks.
        (picture.width.div_ceil(8), picture.height.div_ceil(8))
    };
    for row in 0..rows {
        for column in 0..columns {
            for (index, component) in picture.components.iter().enumerate() {
                let (across, down) = if interleaved {
                    (component.horizontal, component.vertical)
                } else {
                    (1, 1)
                };
                for y in 0..down {
                    for x in 0..across {
                        let at = (row * down + y) * component.wide + column * across + x;
                        visit(index, component.blocks.get(at).ok_or(JpegError::Damaged)?)?;
                    }
                }
            }
        }
    }
    Ok(())
}

/// A symbol and the bits following it.
struct Code {
    ac: bool,
    symbol: u8,
    extra: u16,
    length: u8,
}

/// The magnitude category of `value` and the bits that tell it apart within the category.
fn magnitude(value: i32, most: u8) -> Result<(u8, u16), JpegError> {
    let length = u8::try_from(32 - value.unsigned_abs().leading_zeros()).unwrap_or(32);
    if length > most {
        return Err(JpegError::Damaged);
    }
    let bits = if value < 0 { value - 1 } else { value };
    let mask = (1_i32 << length) - 1;
    Ok((length, u16::try_from(bits & mask).unwrap_or(0)))
}

fn codes(
    block: &[i16; 64],
    previous: &mut i32,
    emit: &mut impl FnMut(Code),
) -> Result<(), JpegError> {
    let dc = i32::from(block[0]);
    let (length, extra) = magnitude(dc - *previous, 11)?;
    *previous = dc;
    emit(Code {
        ac: false,
        symbol: length,
        extra,
        length,
    });
    let mut zeros = 0_u8;
    for at in &ZIGZAG[1..] {
        let value = i32::from(block[*at]);
        if value == 0 {
            zeros += 1;
            continue;
        }
        while zeros > 15 {
            emit(Code {
                ac: true,
                symbol: 0xF0,
                extra: 0,
                length: 0,
            });
            zeros -= 16;
        }
        let (length, extra) = magnitude(value, 10)?;
        emit(Code {
            ac: true,
            symbol: (zeros << 4) | length,
            extra,
            length,
        });
        zeros = 0;
    }
    if zeros > 0 {
        emit(Code {
            ac: true,
            symbol: 0,
            extra: 0,
            length: 0,
        });
    }
    Ok(())
}

/// An optimal table of codes no longer than 16 bits (annex K.2).
struct Table {
    /// Number of codes of each length 1 to 16.
    counts: [u8; 16],
    symbols: Vec<u8>,
    /// Code and its length, by symbol.
    codes: [(u16, u8); 256],
}

impl Table {
    fn fitted(frequencies: &[u64; 256]) -> Self {
        // The extra symbol 256 reserves a code, so none consists of ones only.
        let mut weight = [0_u64; 257];
        weight[..256].copy_from_slice(frequencies);
        weight[256] = 1;
        let mut size = [0_usize; 257];
        let mut chain: [Option<usize>; 257] = [None; 257];
        loop {
            // The two rarest, the later symbol winning ties.
            let rarest = |skip: Option<usize>| {
                (0..257)
                    .rev()
                    .filter(|at| weight[*at] > 0 && Some(*at) != skip)
                    .min_by_key(|at| weight[*at])
            };
            let Some(first) = rarest(None) else { break };
            let Some(second) = rarest(Some(first)) else {
                break;
            };
            weight[first] += weight[second];
            weight[second] = 0;
            let mut tail = first;
            loop {
                size[tail] += 1;
                let Some(next) = chain[tail] else { break };
                tail = next;
            }
            chain[tail] = Some(second);
            let mut next = Some(second);
            while let Some(at) = next {
                size[at] += 1;
                next = chain[at];
            }
        }
        let mut lengths = [0_i32; 258];
        for length in size.into_iter().filter(|length| *length > 0) {
            lengths[length.min(257)] += 1;
        }
        // Shorten codes longer than 16 bits, moving a leaf further up each time.
        for length in (17..258).rev() {
            while lengths[length] > 0 {
                let mut shorter = length - 2;
                while shorter > 0 && lengths[shorter] == 0 {
                    shorter -= 1;
                }
                lengths[length] -= 2;
                lengths[length - 1] += 1;
                lengths[shorter + 1] += 2;
                lengths[shorter] -= 1;
            }
        }
        // Give up the reserved code, which is one of the longest.
        if let Some(longest) = (1..=16).rev().find(|length| lengths[*length] > 0) {
            lengths[longest] -= 1;
        }
        let mut symbols: Vec<u8> = (0..=255)
            .filter(|symbol| size[usize::from(*symbol)] > 0)
            .collect();
        symbols.sort_by_key(|symbol| size[usize::from(*symbol)]);
        let mut counts = [0_u8; 16];
        for (count, length) in counts.iter_mut().zip(1..) {
            *count = u8::try_from(lengths[length]).unwrap_or(0);
        }
        let mut codes = [(0, 0); 256];
        let mut code = 0_u32;
        let mut remaining = symbols.iter();
        for (count, length) in counts.iter().zip(1_u8..) {
            for symbol in remaining.by_ref().take(usize::from(*count)) {
                codes[usize::from(*symbol)] = (u16::try_from(code).unwrap_or(0), length);
                code += 1;
            }
            code <<= 1;
        }
        Self {
            counts,
            symbols,
            codes,
        }
    }
}

struct Writer {
    out: Vec<u8>,
    pending: u64,
    count: u8,
}

impl Writer {
    fn put(&mut self, bits: u16, length: u8) {
        self.pending = (self.pending << length) | u64::from(bits);
        self.count += length;
        while self.count >= 8 {
            self.count -= 8;
            let byte = ((self.pending >> self.count) & 0xFF) as u8;
            self.out.push(byte);
            if byte == 0xFF {
                self.out.push(0);
            }
        }
    }

    /// Fills the last byte with ones.
    fn flush(&mut self) {
        if self.count > 0 {
            let fill = 8 - self.count;
            self.put((1 << fill) - 1, fill);
        }
    }
}

fn segment(out: &mut Vec<u8>, marker: u8, payload: &[u8]) -> Result<(), JpegError> {
    let length = u16::try_from(payload.len() + 2).map_err(|_| JpegError::Damaged)?;
    out.extend([0xFF, marker]);
    out.extend(length.to_be_bytes());
    out.extend_from_slice(payload);
    Ok(())
}

/// The quantiser tables the components use, and each component's table number.
fn quantisers(picture: &Picture<'_>) -> Result<(Vec<[u16; 64]>, Vec<u8>), JpegError> {
    let mut tables: Vec<[u16; 64]> = Vec::new();
    let mut numbers = Vec::new();
    for component in &picture.components {
        let table = component.quantiser.ok_or(JpegError::Damaged)?;
        let number = tables
            .iter()
            .position(|other| *other == table)
            .unwrap_or_else(|| {
                tables.push(table);
                tables.len() - 1
            });
        numbers.push(u8::try_from(number).map_err(|_| JpegError::Damaged)?);
    }
    Ok((tables, numbers))
}

pub(super) fn encode(picture: &Picture<'_>, transposed: bool) -> Result<Vec<u8>, JpegError> {
    let classes = class(picture.components.len() - 1) + 1;
    // DC and AC counts per class.
    let mut frequencies = vec![[[0_u64; 256]; 2]; classes];
    let mut previous = [0; 4];
    each_block(picture, |component, block| {
        codes(block, &mut previous[component], &mut |code| {
            frequencies[class(component)][usize::from(code.ac)][usize::from(code.symbol)] += 1;
        })
    })?;
    let tables: Vec<[Table; 2]> = frequencies
        .iter()
        .map(|pair| [Table::fitted(&pair[0]), Table::fitted(&pair[1])])
        .collect();

    let mut out = vec![0xFF, 0xD8];
    for (marker, payload) in &picture.kept {
        let mut payload = payload.to_vec();
        if transposed {
            transpose_density(*marker, &mut payload);
        }
        segment(&mut out, *marker, &payload)?;
    }
    let (quantisers, numbers) = quantisers(picture)?;
    let mut wide_quantisers = false;
    for (number, table) in (0_u8..).zip(&quantisers) {
        let wide = table.iter().any(|step| *step > 255);
        wide_quantisers |= wide;
        let mut payload = vec![(u8::from(wide) << 4) | number];
        for at in ZIGZAG {
            let bytes = table[at].to_be_bytes();
            payload.extend_from_slice(if wide { &bytes } else { &bytes[1..] });
        }
        segment(&mut out, 0xDB, &payload)?;
    }
    let side = |pixels: usize| {
        u16::try_from(pixels)
            .map(u16::to_be_bytes)
            .map_err(|_| JpegError::Damaged)
    };
    let count = u8::try_from(picture.components.len()).map_err(|_| JpegError::Damaged)?;
    let mut frame = vec![8];
    frame.extend(side(picture.height)?);
    frame.extend(side(picture.width)?);
    frame.push(count);
    for (component, number) in picture.components.iter().zip(&numbers) {
        let sampling = u8::try_from((component.horizontal << 4) | component.vertical)
            .map_err(|_| JpegError::Damaged)?;
        frame.extend([component.id, sampling, *number]);
    }
    // Baseline allows only 8-bit quantiser tables.
    segment(&mut out, if wide_quantisers { 0xC1 } else { 0xC0 }, &frame)?;
    for (number, pair) in (0_u8..).zip(&tables) {
        for (kind, table) in (0_u8..).zip(pair) {
            let mut payload = vec![(kind << 4) | number];
            payload.extend_from_slice(&table.counts);
            payload.extend_from_slice(&table.symbols);
            segment(&mut out, 0xC4, &payload)?;
        }
    }
    let mut scan = vec![count];
    for (index, component) in picture.components.iter().enumerate() {
        let number = u8::try_from(class(index)).map_err(|_| JpegError::Damaged)?;
        scan.extend([component.id, (number << 4) | number]);
    }
    scan.extend([0, 63, 0]);
    segment(&mut out, 0xDA, &scan)?;

    let mut writer = Writer {
        out,
        pending: 0,
        count: 0,
    };
    let mut previous = [0; 4];
    each_block(picture, |component, block| {
        codes(block, &mut previous[component], &mut |code| {
            let table = &tables[class(component)][usize::from(code.ac)];
            let (bits, length) = table.codes[usize::from(code.symbol)];
            writer.put(bits, length);
            writer.put(code.extra, code.length);
        })
    })?;
    writer.flush();
    writer.out.extend([0xFF, 0xD9]);
    Ok(writer.out)
}
