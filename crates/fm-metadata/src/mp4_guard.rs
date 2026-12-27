//! Opening an untrusted MP4/MOV with the `mp4` crate in bounded time and memory.
//!
//! The crate trusts box sizes: a child of size 0 loops forever, some payloads are allocated from
//! a declared size alone, and a few counts drive loops that read nothing. So the boxes it will
//! walk are checked first, the ones nothing here needs (user data, metadata, audio and text
//! sample entries) are presented as `free`, parsing stops after the index, and every read and
//! seek counts against a budget in case something slipped through.

use std::io::{self, Read, Seek, SeekFrom};

/// Largest `moov` box parsed (hours of video index in a few MiB).
const MAX_MOOV_BYTES: u64 = 32 * 1024 * 1024;
const MAX_MOOF_BYTES: u64 = 8 * 1024 * 1024;
const MAX_FTYP_BYTES: u64 = 4 * 1024;
const MAX_TOP_BOXES: usize = 4096;
const MAX_DEPTH: usize = 10;
const MAX_PATCHES: usize = 1024;
/// Most samples one fragment's run may declare.
const MAX_RUN_SAMPLES: u32 = 1 << 20;
/// Highest sample located: finding one walks the samples before it in its chunk.
const MAX_SAMPLE_ID: u32 = 1 << 22;
/// Most sample-to-chunk runs looked through for each sample located.
const MAX_CHUNK_RUNS: usize = 1 << 18;
/// Reads and seeks one file may cost; a large index takes a few million.
const OPERATION_BUDGET: u64 = 32_000_000;

/// The source as the `mp4` crate sees it.
pub(crate) struct Guarded<R> {
    inner: R,
    /// Sorted offsets of box types presented as `free`.
    patches: Vec<u64>,
    position: u64,
    operations: u64,
}

impl<R> Guarded<R> {
    fn spend(&mut self) -> io::Result<()> {
        self.operations += 1;
        if self.operations > OPERATION_BUDGET {
            return Err(io::Error::other("MP4 parse budget exceeded"));
        }
        Ok(())
    }
}

impl<R: Read> Read for Guarded<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.spend()?;
        let read = self.inner.read(buffer)?;
        let start = self.position;
        let end = start + read as u64;
        let first = self.patches.partition_point(|patch| *patch + 4 <= start);
        for &patch in self.patches[first..]
            .iter()
            .take_while(|patch| **patch < end)
        {
            for (at, byte) in (patch..).zip(*b"free") {
                if (start..end).contains(&at) {
                    buffer[(at - start) as usize] = byte;
                }
            }
        }
        self.position = end;
        Ok(read)
    }
}

impl<R: Seek> Seek for Guarded<R> {
    fn seek(&mut self, target: SeekFrom) -> io::Result<u64> {
        self.spend()?;
        self.position = self.inner.seek(target)?;
        Ok(self.position)
    }
}

fn number(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0, |value, byte| (value << 8) | u64::from(*byte))
}

/// Whether the children filling `payload` (at file offset `base`) are safe to parse; notes the
/// boxes to hide. `parent` is the type of the box they are in.
fn check_children(
    payload: &[u8],
    base: u64,
    parent: &[u8; 4],
    depth: usize,
    patches: &mut Vec<u64>,
) -> Option<()> {
    let mut at = 0;
    while at < payload.len() {
        let header = payload.get(at..at + 8)?;
        let size = usize::try_from(number(&header[..4])).ok()?;
        let kind: [u8; 4] = header[4..].try_into().ok()?;
        // 64-bit sizes have no place inside an index this small.
        if size < 8 || size > payload.len() - at {
            return None;
        }
        check_box(
            &payload[at + 8..at + size],
            base + at as u64,
            &kind,
            parent,
            depth,
            patches,
        )?;
        at += size;
        // Only the first sample entry is parsed.
        if parent == b"stsd" {
            break;
        }
    }
    Some(())
}

/// [`check_children`] for one box starting at file offset `offset`.
fn check_box(
    payload: &[u8],
    offset: u64,
    kind: &[u8; 4],
    parent: &[u8; 4],
    depth: usize,
    patches: &mut Vec<u64>,
) -> Option<()> {
    let hidden = matches!(kind, b"udta" | b"meta") && matches!(parent, b"moov" | b"trak")
        || matches!(kind, b"mp4a" | b"tx3g") && parent == b"stsd";
    if hidden {
        if patches.len() >= MAX_PATCHES {
            return None;
        }
        patches.push(offset + 4);
        return Some(());
    }
    let skipped = match kind {
        b"trak" | b"edts" | b"mdia" | b"minf" | b"dinf" | b"stbl" | b"mvex" | b"traf" => 0,
        // Version, flags and an entry count precede the children.
        b"stsd" | b"dref" => 8,
        b"trun" => {
            let count = number(payload.get(4..8)?);
            return (count <= u64::from(MAX_RUN_SAMPLES)).then_some(());
        }
        _ => return Some(()),
    };
    if depth >= MAX_DEPTH {
        return None;
    }
    check_children(
        payload.get(skipped..)?,
        offset + 8 + skipped as u64,
        kind,
        depth + 1,
        patches,
    )
}

/// Walks the top-level boxes up to the end of the index. Returns where parsing may stop and the
/// boxes to hide.
fn plan<R: Read + Seek>(reader: &mut R, length: u64) -> Option<(u64, Vec<u64>)> {
    let mut patches = Vec::new();
    let mut offset = 0_u64;
    let (mut has_type, mut has_movie, mut fragmented) = (false, false, false);
    for _ in 0..MAX_TOP_BOXES {
        if offset.checked_add(8).is_none_or(|end| end > length) {
            break;
        }
        reader.seek(SeekFrom::Start(offset)).ok()?;
        let mut header = [0; 8];
        reader.read_exact(&mut header).ok()?;
        let kind: [u8; 4] = header[4..].try_into().ok()?;
        let (mut size, mut head) = (number(&header[..4]), 8);
        if size == 1 {
            let mut large = [0; 8];
            reader.read_exact(&mut large).ok()?;
            (size, head) = (u64::from_be_bytes(large), 16);
        } else if size == 0 {
            // To the end of the file; the crate stops here too.
            break;
        }
        let end = offset.checked_add(size)?;
        if size < head || end > length {
            return None;
        }
        match &kind {
            b"ftyp" => {
                if head != 8 || !(16..=MAX_FTYP_BYTES).contains(&size) {
                    return None;
                }
                has_type = true;
            }
            b"moov" | b"moof" => {
                let limit = if &kind == b"moov" {
                    MAX_MOOV_BYTES
                } else {
                    MAX_MOOF_BYTES
                };
                if size > limit {
                    return None;
                }
                let mut payload = vec![0; usize::try_from(size - head).ok()?];
                reader.read_exact(&mut payload).ok()?;
                check_children(&payload, offset + head, &kind, 0, &mut patches)?;
                if &kind == b"moov" {
                    has_movie = true;
                    fragmented = has_child(&payload, b"mvex");
                } else {
                    fragmented = false;
                }
            }
            b"emsg" => {
                if patches.len() >= MAX_PATCHES {
                    return None;
                }
                patches.push(offset + 4);
            }
            _ => {}
        }
        offset = end;
        if has_type && has_movie && !fragmented {
            break;
        }
    }
    (has_type && has_movie).then_some((offset, patches))
}

/// Whether the (already checked) children in `payload` include a box of `kind`.
fn has_child(payload: &[u8], kind: &[u8; 4]) -> bool {
    let mut at = 0;
    while let Some(header) = payload.get(at..at + 8) {
        if &header[4..] == kind {
            return true;
        }
        match usize::try_from(number(&header[..4])) {
            Ok(size) if size >= 8 => at += size,
            _ => break,
        }
    }
    false
}

/// The parsed index of the `length`-byte MP4/MOV behind `reader`; `None` when it is not one, or
/// not one that is safe to parse.
pub(crate) fn read_header<R: Read + Seek>(
    mut reader: R,
    length: u64,
) -> Option<mp4::Mp4Reader<Guarded<R>>> {
    let (end, mut patches) = plan(&mut reader, length)?;
    patches.sort_unstable();
    reader.seek(SeekFrom::Start(0)).ok()?;
    let guarded = Guarded {
        inner: reader,
        patches,
        position: 0,
        operations: 0,
    };
    mp4::Mp4Reader::read_header(guarded, end).ok()
}

/// The declared size of a sample that is safe to read: the crate divides by the samples per
/// chunk, walks the samples before this one and allocates the size before reading. `None` for a
/// sample it should not be asked for.
pub(crate) fn sample_size_if_readable(track: &mp4::Mp4Track, sample_id: u32) -> Option<u32> {
    if sample_id == 0 || sample_id > MAX_SAMPLE_ID || sample_id > track.sample_count() {
        return None;
    }
    if !track.trafs.is_empty() {
        let mut index = sample_id - 1;
        for run in track.trafs.iter().filter_map(|traf| traf.trun.as_ref()) {
            if index < run.sample_count {
                return run.sample_sizes.get(index as usize).copied();
            }
            index -= run.sample_count;
        }
        return None;
    }
    let stbl = &track.trak.mdia.minf.stbl;
    if stbl.stsc.entries.len() > MAX_CHUNK_RUNS
        || stbl
            .stsc
            .entries
            .iter()
            .any(|entry| entry.samples_per_chunk == 0 || entry.first_chunk == 0)
    {
        return None;
    }
    match stbl.stsz.sample_size {
        0 => stbl.stsz.sample_sizes.get(sample_id as usize - 1).copied(),
        uniform => Some(uniform),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;
    use crate::bmff::box_bytes_for_tests as boxed;

    fn file(moov_children: &[u8]) -> Vec<u8> {
        [
            boxed(b"ftyp", b"isom\0\0\0\0isom"),
            boxed(b"moov", moov_children),
        ]
        .concat()
    }

    /// `None` when parsing does not come back in time.
    fn parses(bytes: Vec<u8>) -> Option<bool> {
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let length = bytes.len() as u64;
            let _ = sender.send(read_header(Cursor::new(bytes), length).is_some());
        });
        receiver.recv_timeout(Duration::from_secs(10)).ok()
    }

    fn movie_header() -> Vec<u8> {
        boxed(b"mvhd", &[0; 100])
    }

    /// A box header claiming size 0, followed by room for another header.
    const EMPTY: &[u8] = b"\0\0\0\0free\0\0\0\0\0\0\0\0";

    #[test]
    fn a_child_of_size_zero_is_refused_at_every_level() {
        let nested = |path: &[&[u8; 4]]| {
            path.iter()
                .rev()
                .fold(EMPTY.to_vec(), |inner, kind| boxed(kind, &inner))
        };
        for path in [
            &[][..],
            &[b"trak"],
            &[b"trak", b"mdia"],
            &[b"trak", b"mdia", b"minf"],
            &[b"trak", b"mdia", b"minf", b"stbl"],
            &[b"mvex"],
        ] {
            let children = [movie_header(), nested(path)].concat();
            assert_eq!(parses(file(&children)), Some(false), "{path:?}");
        }
        assert_eq!(parses(file(&movie_header())), Some(true));
    }

    #[test]
    fn user_data_and_metadata_are_never_parsed() {
        // An item list with an empty box, and a metadata payload declaring 4 GiB.
        let udta = boxed(b"udta", EMPTY);
        let meta = boxed(b"meta", &[0xFF; 32]);
        let children = [movie_header(), udta, meta].concat();
        assert_eq!(parses(file(&children)), Some(true));
    }

    #[test]
    fn a_run_of_billions_of_samples_is_refused() {
        let run = boxed(b"trun", &[0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF]);
        let children = [movie_header(), boxed(b"traf", &run)].concat();
        assert_eq!(parses(file(&children)), Some(false));
    }

    #[test]
    fn an_oversized_index_is_refused_before_it_is_read() {
        let mut bytes = boxed(b"ftyp", b"isom\0\0\0\0isom");
        let size = u32::try_from(MAX_MOOV_BYTES + 9).expect("fits");
        bytes.extend_from_slice(&size.to_be_bytes());
        bytes.extend_from_slice(b"moov");
        let length = u64::from(size) + 20;
        assert!(read_header(Cursor::new(bytes), length).is_none());
    }

    #[test]
    fn a_patched_type_reads_as_free_across_split_reads() {
        let mut guarded = Guarded {
            inner: Cursor::new(b"0123udta89".to_vec()),
            patches: vec![4],
            position: 0,
            operations: 0,
        };
        let mut all = Vec::new();
        let mut piece = [0; 3];
        loop {
            let read = guarded.read(&mut piece).expect("read");
            if read == 0 {
                break;
            }
            all.extend_from_slice(&piece[..read]);
        }
        assert_eq!(all, b"0123free89");
    }
}
