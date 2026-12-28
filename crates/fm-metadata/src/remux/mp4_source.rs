//! The index of a non-fragmented MP4 or QuickTime file.

use std::io::{Read, Seek};

use super::codec::{self, Codec, TrackConfig};
use super::source::{Source, be};
use super::subtitle::{MAX_CUES, SubtitleFormat};
use super::table::{self, TableTrack};
use super::{Cue, MAX_TRACKS, Opened, RemuxError, Track, TrackKind};

const MAX_MOOV_BYTES: u64 = 32 * 1024 * 1024;
const MAX_TOP_BOXES: usize = 4096;
/// Most samples of all tracks together.
const MAX_SAMPLES: u64 = 4_000_000;

const DAMAGED: RemuxError = RemuxError::Malformed("the MP4 index is inconsistent");

/// The boxes filling `data`; stops at the first that does not fit.
fn boxes(data: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let mut rest = data;
    std::iter::from_fn(move || {
        let size = usize::try_from(be(rest.get(..4)?)).ok()?;
        let kind = rest.get(4..8)?;
        let body = rest.get(8..size)?;
        rest = &rest[size..];
        Some((kind, body))
    })
    .take(65_536)
}

fn child<'a>(data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(data)
        .find(|(found, _)| found == kind)
        .map(|(_, body)| body)
}

fn path<'a>(data: &'a [u8], kinds: &[&[u8; 4]]) -> Option<&'a [u8]> {
    kinds.iter().try_fold(data, |data, kind| child(data, kind))
}

fn number(data: &[u8], at: usize, width: usize) -> Result<u64, RemuxError> {
    data.get(at..at.saturating_add(width))
        .map(be)
        .ok_or(DAMAGED)
}

/// The entries of a table box: version and flags, a count, then `width` bytes each.
fn entries(data: &[u8], skip: usize, width: usize) -> Result<&[u8], RemuxError> {
    let count = usize::try_from(number(data, skip - 4, 4)?).map_err(|_| DAMAGED)?;
    count
        .checked_mul(width)
        .and_then(|bytes| data.get(skip..skip.checked_add(bytes)?))
        .ok_or(DAMAGED)
}

fn find_movie<R: Read + Seek>(source: &mut Source<R>) -> Result<Vec<u8>, RemuxError> {
    let mut at = 0_u64;
    for _ in 0..MAX_TOP_BOXES {
        if at + 8 > source.len() {
            break;
        }
        let mut header = [0; 8];
        source.read_at(at, &mut header)?;
        let (mut size, mut head) = (be(&header[..4]), 8);
        if size == 1 {
            let mut large = [0; 8];
            source.read_at(at + 8, &mut large)?;
            (size, head) = (be(&large), 16);
        } else if size == 0 {
            size = source.len() - at;
        }
        if size < head {
            break;
        }
        if &header[4..] == b"moov" {
            return source.bytes(at + head, size - head, MAX_MOOV_BYTES);
        }
        at = at.checked_add(size).ok_or(DAMAGED)?;
    }
    Err(RemuxError::Malformed("there is no movie index"))
}

pub(super) fn open<R: Read + Seek>(source: &mut Source<R>) -> Result<Opened, RemuxError> {
    let movie = find_movie(source)?;
    if child(&movie, b"mvex").is_some() {
        // Already fragmented: web views play that as it is.
        return Err(RemuxError::UnsupportedContainer);
    }
    let mut tracks = Vec::new();
    let mut tables = Vec::new();
    let mut total = 0_u64;
    let mut duration = 0_i64;
    for (_, trak) in boxes(&movie)
        .filter(|(kind, _)| kind == b"trak")
        .take(MAX_TRACKS)
    {
        let Some((mut track, table, length)) = read_track(trak, &mut total)? else {
            continue;
        };
        let first = match table.samples.first() {
            Some(sample) if track.kind == TrackKind::Audio || track.codec == Codec::Vp9 => source
                .bytes(sample.offset, u64::from(sample.length.min(4096)), 4096)
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        track.codec_string = codec::describe(&track.codec, &mut track.config, &first);
        duration = duration.max(length);
        tracks.push(track);
        tables.push(table);
    }
    let index = table::Index { tracks: tables };
    let starts = index.starts();
    Ok(Opened {
        index: super::Index::Mp4(index),
        tracks,
        duration,
        starts,
    })
}

fn language(packed: u64) -> Option<String> {
    let code: String = [10, 5, 0]
        .iter()
        .map(|shift| char::from(0x60 + ((packed >> shift) & 0x1F) as u8))
        .collect();
    (code.chars().all(|c| c.is_ascii_lowercase()) && code != "und").then_some(code)
}

/// The decode configuration inside an `esds` payload: object type and specific info.
fn esds(data: &[u8]) -> Option<(u8, Vec<u8>)> {
    let mut at = 4;
    let mut object = None;
    // ES descriptor, decoder configuration, specific info: each a tag and a variable length.
    for _ in 0..8 {
        let tag = *data.get(at)?;
        at += 1;
        let mut length = 0_usize;
        for _ in 0..4 {
            let byte = *data.get(at)?;
            at += 1;
            length = length << 7 | usize::from(byte & 0x7F);
            if byte & 0x80 == 0 {
                break;
            }
        }
        match tag {
            3 => {
                let flags = *data.get(at + 2)?;
                at += 3 + if flags & 0x80 != 0 { 2 } else { 0 };
                if flags & 0x40 != 0 {
                    at += 1 + usize::from(*data.get(at)?);
                }
                if flags & 0x20 != 0 {
                    at += 2;
                }
            }
            4 => {
                object = Some(*data.get(at)?);
                at += 13;
            }
            5 => return Some((object?, data.get(at..at.checked_add(length)?)?.to_vec())),
            _ => break,
        }
    }
    Some((object?, Vec::new()))
}

/// An `OpusHead` from the big-endian `dOps` payload.
fn opus_head(dops: &[u8]) -> Option<Vec<u8>> {
    let d = dops.get(..11)?;
    let mut head = b"OpusHead\x01".to_vec();
    head.extend_from_slice(&[d[1], d[3], d[2], d[7], d[6], d[5], d[4], d[9], d[8]]);
    head.extend_from_slice(&dops[10..]);
    Some(head)
}

fn sample_entry(kind: &[u8], entry: &[u8], config: &mut TrackConfig) -> Result<Codec, RemuxError> {
    let name = || Codec::Other(String::from_utf8_lossy(kind).trim().to_owned());
    let video = |config: &mut TrackConfig, inner: &[u8; 4], codec: Codec| {
        config.width = number(entry, 24, 2)? as u16;
        config.height = number(entry, 26, 2)? as u16;
        config.private = child(entry.get(78..).unwrap_or_default(), inner)
            .unwrap_or_default()
            .to_vec();
        Ok(codec)
    };
    match kind {
        b"avc1" | b"avc3" => video(config, b"avcC", Codec::H264),
        b"hvc1" | b"hev1" => video(config, b"hvcC", Codec::Hevc),
        b"vp09" => video(config, b"vpcC", Codec::Vp9),
        b"av01" => video(config, b"av1C", Codec::Av1),
        b"mp4v" => Ok(Codec::Other("MPEG-4 Part 2".to_owned())),
        b"apch" | b"apcn" | b"apcs" | b"apco" | b"ap4h" => Ok(Codec::Other("ProRes".to_owned())),
        b"mp4a" | b"Opus" | b"ac-3" | b"ec-3" | b"fLaC" | b".mp3" => {
            let version = number(entry, 8, 2)?;
            config.channels = number(entry, 16, 2)? as u16;
            config.sample_rate = (number(entry, 24, 4)? >> 16) as u32;
            let skip = 28
                + match version {
                    1 => 16,
                    2 => 36,
                    _ => 0,
                };
            let inner = entry.get(skip..).unwrap_or_default();
            Ok(match kind {
                b"Opus" => {
                    config.private = child(inner, b"dOps").and_then(opus_head).ok_or(DAMAGED)?;
                    Codec::Opus
                }
                b"ac-3" => Codec::Ac3,
                b"ec-3" => Codec::Eac3,
                b".mp3" => Codec::Mp3,
                b"fLaC" => {
                    let blocks = child(inner, b"dfLa")
                        .and_then(|d| d.get(4..))
                        .ok_or(DAMAGED)?;
                    config.private = [b"fLaC", blocks].concat();
                    Codec::Flac
                }
                _ => {
                    let found = child(inner, b"esds")
                        .or_else(|| path(inner, &[b"wave", b"esds"]))
                        .and_then(esds);
                    match found {
                        Some((0x40 | 0x66..=0x68, specific)) => {
                            config.private = specific;
                            Codec::Aac
                        }
                        Some((0x69 | 0x6B, _)) => Codec::Mp3,
                        Some((0xA5, _)) => Codec::Ac3,
                        Some((0xA6, _)) => Codec::Eac3,
                        Some((0xA9..=0xAC, _)) => Codec::Dts,
                        _ => Codec::Other("MPEG-4 audio".to_owned()),
                    }
                }
            })
        }
        b"dtsc" | b"dtsh" | b"dtsl" | b"dtse" => Ok(Codec::Dts),
        b"tx3g" | b"text" => Ok(Codec::Text(SubtitleFormat::Srt)),
        _ => Ok(name()),
    }
}

/// One `trak`: the track, its samples and its length in nanoseconds. `None` for tracks that are
/// neither pictures, sound nor text.
fn read_track(
    trak: &[u8],
    total: &mut u64,
) -> Result<Option<(Track, TableTrack, i64)>, RemuxError> {
    let header = child(trak, b"tkhd").ok_or(DAMAGED)?;
    let wide = header.first() == Some(&1);
    let id = number(header, if wide { 20 } else { 12 }, 4)? as u32;
    let enabled = number(header, 0, 4)? & 1 != 0;
    let media = child(trak, b"mdia").ok_or(DAMAGED)?;
    let kind = match child(media, b"hdlr").and_then(|hdlr| hdlr.get(8..12)) {
        Some(b"vide") => TrackKind::Video,
        Some(b"soun") => TrackKind::Audio,
        Some(b"sbtl" | b"text" | b"subt") => TrackKind::Subtitle,
        _ => return Ok(None),
    };
    let times = child(media, b"mdhd").ok_or(DAMAGED)?;
    let wide = times.first() == Some(&1);
    let scale = number(times, if wide { 20 } else { 12 }, 4)?;
    let length = number(times, if wide { 24 } else { 16 }, if wide { 8 } else { 4 })?;
    if scale == 0 {
        return Err(DAMAGED);
    }
    let nanos = |ticks: i128| {
        (ticks * 1_000_000_000 / i128::from(scale)).clamp(i64::MIN.into(), i64::MAX.into()) as i64
    };
    let stbl = path(media, &[b"minf", b"stbl"]).ok_or(DAMAGED)?;
    let description = child(stbl, b"stsd").ok_or(DAMAGED)?;
    let (entry_kind, entry) = boxes(description.get(8..).ok_or(DAMAGED)?)
        .next()
        .ok_or(DAMAGED)?;
    let mut config = TrackConfig::default();
    let codec = sample_entry(entry_kind, entry, &mut config)?;
    let samples = read_samples(trak, stbl, nanos, total)?;
    let track = Track {
        id,
        kind,
        codec,
        codec_string: None,
        language: number(times, if wide { 32 } else { 20 }, 2)
            .ok()
            .and_then(language),
        name: None,
        default: enabled,
        config,
    };
    Ok(Some((
        track,
        TableTrack { id, kind, samples },
        nanos(i128::from(length)),
    )))
}

/// The media time at which the presentation starts (the first real edit).
fn edit_start(trak: &[u8]) -> i64 {
    let Some(list) = path(trak, &[b"edts", b"elst"]) else {
        return 0;
    };
    let wide = list.first() == Some(&1);
    let width = if wide { 20 } else { 12 };
    let Ok(edits) = entries(list, 8, width) else {
        return 0;
    };
    edits
        .chunks_exact(width)
        .take(16)
        .map(|edit| {
            if wide {
                be(&edit[8..16]) as i64
            } else {
                i64::from(be(&edit[4..8]) as u32 as i32)
            }
        })
        .find(|time| *time >= 0)
        .unwrap_or(0)
}

fn read_samples(
    trak: &[u8],
    stbl: &[u8],
    nanos: impl Fn(i128) -> i64,
    total: &mut u64,
) -> Result<Vec<super::Sample>, RemuxError> {
    let sizes = child(stbl, b"stsz").ok_or(DAMAGED)?;
    let uniform = number(sizes, 4, 4)? as u32;
    let count = number(sizes, 8, 4)?;
    *total = total.saturating_add(count);
    if *total > MAX_SAMPLES {
        return Err(RemuxError::TooLarge);
    }
    let count = count as usize;
    let size_table = if uniform == 0 {
        entries(sizes, 12, 4)?
    } else {
        &[]
    };
    let (chunks, chunk_width) = match child(stbl, b"stco") {
        Some(table) => (entries(table, 8, 4)?, 4),
        None => (entries(child(stbl, b"co64").ok_or(DAMAGED)?, 8, 8)?, 8),
    };
    let to_chunk: Vec<(u64, u64)> = entries(child(stbl, b"stsc").ok_or(DAMAGED)?, 8, 12)?
        .as_chunks::<12>()
        .0
        .iter()
        .map(|run| (be(&run[..4]), be(&run[4..8])))
        .collect();
    let times = entries(child(stbl, b"stts").ok_or(DAMAGED)?, 8, 8)?;
    let mut deltas = times
        .as_chunks::<8>()
        .0
        .iter()
        .flat_map(|run| std::iter::repeat_n(be(&run[4..]), be(&run[..4]) as usize));
    let offsets_table = match child(stbl, b"ctts") {
        Some(table) => entries(table, 8, 8)?,
        None => &[],
    };
    let mut composition = offsets_table.as_chunks::<8>().0.iter().flat_map(|run| {
        std::iter::repeat_n(
            i64::from(be(&run[4..]) as u32 as i32),
            be(&run[..4]) as usize,
        )
    });
    let keys = match child(stbl, b"stss") {
        Some(table) => Some(entries(table, 8, 4)?),
        None => None,
    };
    let mut keys = keys.map(|table| {
        table
            .as_chunks::<4>()
            .0
            .iter()
            .map(|word| be(word))
            .peekable()
    });

    let start = edit_start(trak);
    let prefix = table::no_prefix();
    let mut samples = Vec::with_capacity(count);
    let mut run = 0;
    let mut time = 0_i64;
    for (chunk_index, chunk) in chunks.chunks_exact(chunk_width).enumerate() {
        let chunk_number = chunk_index as u64 + 1;
        while to_chunk
            .get(run + 1)
            .is_some_and(|(first, _)| *first <= chunk_number)
        {
            run += 1;
        }
        let per_chunk = to_chunk.get(run).ok_or(DAMAGED)?.1;
        let mut offset = be(chunk);
        for _ in 0..per_chunk {
            if samples.len() >= count {
                break;
            }
            let at = samples.len();
            let length = if uniform == 0 {
                number(size_table, at * 4, 4)? as u32
            } else {
                uniform
            };
            let delta = deltas.next().unwrap_or(0) as i64;
            let shown = composition.next().unwrap_or(0);
            let number = at as u64 + 1;
            let key = keys.as_mut().is_none_or(|keys| {
                while keys.peek().is_some_and(|key| *key < number) {
                    keys.next();
                }
                keys.peek() == Some(&number)
            });
            samples.push(super::Sample {
                pts: nanos(i128::from(time) + i128::from(shown) - i128::from(start)),
                // Decode times stay unshifted: MP4 fragments cannot start before zero.
                dts: Some(nanos(i128::from(time))),
                duration: nanos(i128::from(delta)),
                key,
                offset,
                length,
                prefix: prefix.clone(),
            });
            time = time.saturating_add(delta);
            offset = offset.saturating_add(u64::from(length));
        }
        if samples.len() >= count {
            break;
        }
    }
    Ok(samples)
}

/// The lines of a timed-text track.
pub(super) fn subtitles<R: Read + Seek>(
    index: &table::Index,
    source: &mut Source<R>,
    id: u32,
) -> Result<Vec<Cue>, RemuxError> {
    let track = index
        .tracks
        .iter()
        .find(|track| track.id == id)
        .ok_or(RemuxError::NotAvailable)?;
    let mut cues = Vec::new();
    for sample in track.samples.iter().take(MAX_CUES * 2) {
        if sample.length <= 2 {
            continue;
        }
        let data = source.bytes(sample.offset, u64::from(sample.length.min(8192)), 8192)?;
        let length = usize::from(u16::from_be_bytes([data[0], data[1]])).min(data.len() - 2);
        let text = &data[2..2 + length];
        let text = match text {
            [0xFE, 0xFF, rest @ ..] => String::from_utf16_lossy(
                &rest
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
                    .collect::<Vec<_>>(),
            ),
            _ => String::from_utf8_lossy(text).into_owned(),
        };
        if text.is_empty() {
            continue;
        }
        let start_ms = (sample.pts.max(0) / 1_000_000) as u64;
        cues.push(Cue {
            start_ms,
            end_ms: start_ms + (sample.duration.max(0) / 1_000_000) as u64,
            text,
        });
    }
    Ok(cues)
}
