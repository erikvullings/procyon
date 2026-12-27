//! Just enough of the ISO base media box layout (HEIF, AVIF, Canon CR3) to find the previews
//! inside, reading box headers and seeking past everything else.

use std::io::{self, Read, Seek, SeekFrom};

/// Most boxes one level of an untrusted file may hold.
const MAX_BOXES: usize = 1024;

/// One box: its type and where its payload is.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BoxSpan {
    pub(crate) kind: [u8; 4],
    pub(crate) start: u64,
    pub(crate) end: u64,
}

impl BoxSpan {
    pub(crate) fn len(self) -> u64 {
        self.end.saturating_sub(self.start)
    }

    /// The payload, when it is no longer than `limit`.
    pub(crate) fn read<R: Read + Seek>(self, reader: &mut R, limit: u64) -> io::Result<Vec<u8>> {
        if self.len() > limit {
            return Err(io::ErrorKind::InvalidData.into());
        }
        reader.seek(SeekFrom::Start(self.start))?;
        let mut bytes = Vec::new();
        reader.take(self.len()).read_to_end(&mut bytes)?;
        Ok(bytes)
    }
}

/// The boxes lying between `start` and `end`. A damaged header ends the list.
pub(crate) fn boxes<R: Read + Seek>(reader: &mut R, start: u64, end: u64) -> Vec<BoxSpan> {
    let mut found = Vec::new();
    let mut offset = start;
    while found.len() < MAX_BOXES && offset.checked_add(8).is_some_and(|next| next <= end) {
        let Ok(header) = read_array::<R, 8>(reader, offset) else {
            break;
        };
        let [a, b, c, d, kind @ ..] = header;
        let (mut size, mut head) = (u64::from(u32::from_be_bytes([a, b, c, d])), 8);
        if size == 1 {
            let Ok(large) = read_array::<R, 8>(reader, offset + 8) else {
                break;
            };
            (size, head) = (u64::from_be_bytes(large), 16);
        } else if size == 0 {
            size = end - offset;
        }
        let Some(next) = offset.checked_add(size) else {
            break;
        };
        if size < head || next > end {
            break;
        }
        found.push(BoxSpan {
            kind,
            start: offset + head,
            end: next,
        });
        offset = next;
    }
    found
}

/// The first box of `kind` among `spans`.
pub(crate) fn find(spans: &[BoxSpan], kind: &[u8; 4]) -> Option<BoxSpan> {
    spans.iter().copied().find(|span| &span.kind == kind)
}

pub(crate) fn read_array<R: Read + Seek, const N: usize>(
    reader: &mut R,
    offset: u64,
) -> io::Result<[u8; N]> {
    reader.seek(SeekFrom::Start(offset))?;
    let mut bytes = [0; N];
    reader.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// A box of `kind` around `payload`, for fixtures.
pub(crate) fn box_bytes_for_tests(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let size = u32::try_from(payload.len() + 8).unwrap_or(u32::MAX);
    [&size.to_be_bytes()[..], kind, payload].concat()
}
