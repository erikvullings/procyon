//! The index of an AVI file (RIFF), including files without `idx1` and OpenDML extensions.

use std::io::{Read, Seek};

use super::codec::{self, Codec, TrackConfig};
use super::source::Source;
use super::table::{self, TableTrack};
use super::{MAX_TRACKS, Opened, RemuxError, Sample, Track, TrackKind};

const MAX_HEADER_BYTES: u64 = 4 * 1024 * 1024;
const MAX_INDEX_BYTES: u64 = 64 * 1024 * 1024;
const MAX_CHUNKS: usize = 3_000_000;
const DAMAGED: RemuxError = RemuxError::Malformed("the AVI structure is inconsistent");

fn le(bytes: &[u8], at: usize, width: usize) -> Result<u64, RemuxError> {
    bytes
        .get(at..at.saturating_add(width))
        .map(|bytes| {
            bytes
                .iter()
                .rev()
                .fold(0, |value, byte| value << 8 | u64::from(*byte))
        })
        .ok_or(DAMAGED)
}

/// The chunks filling `data`.
fn chunks(data: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let mut rest = data;
    std::iter::from_fn(move || {
        let kind = rest.get(..4)?;
        let size = usize::try_from(le(rest, 4, 4).ok()?).ok()?;
        let body = rest.get(8..size.checked_add(8)?)?;
        rest = rest.get(8 + size + (size & 1)..).unwrap_or_default();
        Some((kind, body))
    })
    .take(4096)
}

struct Stream {
    track: Track,
    scale: u64,
    rate: u64,
    start: u64,
    /// Bytes per time unit for constant-rate audio; 0 when each chunk is one unit.
    unit: u64,
    samples: Vec<Sample>,
    /// Chunks (empty ones too) or bytes seen so far.
    clock: u64,
}

impl Stream {
    fn push(&mut self, offset: u64, length: u64, key: bool) -> Result<(), RemuxError> {
        let ticks = self.start + self.clock.checked_div(self.unit).unwrap_or(self.clock);
        let pts = (u128::from(ticks) * u128::from(self.scale) * 1_000_000_000
            / u128::from(self.rate))
        .min(i64::MAX as u128) as i64;
        self.clock += if self.unit > 0 { length } else { 1 };
        // An empty chunk repeats the previous frame.
        if length == 0 {
            return Ok(());
        }
        let video = self.track.kind == TrackKind::Video;
        self.samples.push(Sample {
            pts,
            dts: video.then_some(pts),
            duration: 0,
            key: !video || key,
            offset,
            length: u32::try_from(length).map_err(|_| RemuxError::TooLarge)?,
            prefix: table::no_prefix(),
        });
        Ok(())
    }
}

fn video_codec(fourcc: &[u8]) -> Codec {
    match fourcc.to_ascii_uppercase().as_slice() {
        b"H264" | b"X264" | b"AVC1" => Codec::H264,
        b"HEVC" | b"H265" | b"HVC1" => Codec::Hevc,
        b"XVID" | b"DIVX" | b"DX50" | b"FMP4" | b"MP4V" | b"DIV3" => {
            Codec::Other("MPEG-4 Part 2".to_owned())
        }
        b"MJPG" => Codec::Other("Motion JPEG".to_owned()),
        b"WMV3" | b"WMV2" | b"WMV1" => Codec::Other("WMV".to_owned()),
        other => Codec::Other(String::from_utf8_lossy(other).trim().to_owned()),
    }
}

fn audio_codec(tag: u64) -> Codec {
    match tag {
        0x0055 => Codec::Mp3,
        0x2000 => Codec::Ac3,
        0x00FF | 0x706D => Codec::Aac,
        0x2001 => Codec::Dts,
        0x0001 => Codec::Other("PCM".to_owned()),
        0x0050 => Codec::Other("MP2".to_owned()),
        0x0160..=0x0163 => Codec::Other("WMA".to_owned()),
        other => Codec::Other(format!("audio format {other:#06x}")),
    }
}

fn read_stream(list: &[u8], id: u32) -> Result<Option<Stream>, RemuxError> {
    let find = |kind: &[u8]| chunks(list).find(|(found, _)| *found == kind).map(|c| c.1);
    let (Some(header), Some(format)) = (find(b"strh"), find(b"strf")) else {
        return Ok(None);
    };
    let mut config = TrackConfig::default();
    let (kind, codec, unit) = match header.get(..4) {
        Some(b"vids") => {
            config.width = le(format, 4, 4)? as u16;
            config.height = (le(format, 8, 4)? as u32 as i32).unsigned_abs() as u16;
            let codec = video_codec(format.get(16..20).ok_or(DAMAGED)?);
            config.private = format.get(40..).unwrap_or_default().to_vec();
            (TrackKind::Video, codec, 0)
        }
        Some(b"auds") => {
            config.channels = le(format, 2, 2)? as u16;
            config.sample_rate = le(format, 4, 4)? as u32;
            let codec = audio_codec(le(format, 0, 2)?);
            config.private = format.get(18..).unwrap_or_default().to_vec();
            config.split_frames = matches!(codec, Codec::Mp3 | Codec::Ac3);
            (TrackKind::Audio, codec, le(header, 44, 4)?)
        }
        _ => return Ok(None),
    };
    let (scale, rate) = (le(header, 20, 4)?, le(header, 24, 4)?);
    if scale == 0 || rate == 0 {
        return Err(DAMAGED);
    }
    Ok(Some(Stream {
        track: Track {
            id,
            kind,
            codec,
            codec_string: None,
            language: None,
            name: None,
            default: false,
            config,
        },
        scale,
        rate,
        start: le(header, 28, 4)?,
        unit,
        samples: Vec::new(),
        clock: 0,
    }))
}

/// Which stream a `movi` chunk id such as `01wb` belongs to.
fn stream_of(id: &[u8]) -> Option<usize> {
    let digit = |byte: u8| char::from(byte).to_digit(10);
    if !matches!(&id[2..], b"dc" | b"db" | b"wb") {
        return None;
    }
    Some((digit(id[0])? * 10 + digit(id[1])?) as usize)
}

fn chunk_header<R: Read + Seek>(
    source: &mut Source<R>,
    at: u64,
) -> Result<([u8; 4], u64), RemuxError> {
    let mut header = [0; 8];
    source.read_at(at, &mut header)?;
    Ok((
        [header[0], header[1], header[2], header[3]],
        le(&header, 4, 4)?,
    ))
}

/// Whether an H.264 frame starting at `offset` can be decoded on its own.
fn starts_keyframe<R: Read + Seek>(source: &mut Source<R>, offset: u64, length: u64) -> bool {
    source
        .bytes(offset, length.min(128), 128)
        .is_ok_and(|head| {
            codec::nal_units(&head)
                .iter()
                .any(|unit| matches!(unit[0] & 0x1F, 5 | 7))
        })
}

/// Whether the first frames hold bidirectionally predicted ones.
fn reorders<R: Read + Seek>(
    source: &mut Source<R>,
    samples: &[Sample],
) -> Result<bool, RemuxError> {
    for sample in samples.iter().take(32) {
        let head = source.bytes(sample.offset, u64::from(sample.length).min(4096), 4096)?;
        if codec::has_b_slice(&head) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Walks the chunks of a `movi` list, entering `rec ` lists.
fn walk_movie<R: Read + Seek>(
    source: &mut Source<R>,
    mut at: u64,
    end: u64,
    streams: &mut [Option<Stream>],
    seen: &mut usize,
) -> Result<(), RemuxError> {
    while at + 8 <= end {
        *seen += 1;
        if *seen > MAX_CHUNKS {
            return Err(RemuxError::TooLarge);
        }
        let (id, size) = chunk_header(source, at)?;
        if &id == b"LIST" {
            at += 12;
            continue;
        }
        if at + 8 + size > end {
            break;
        }
        if let Some(stream) = stream_of(&id)
            .and_then(|number| streams.get_mut(number))
            .and_then(Option::as_mut)
        {
            let key =
                stream.track.kind == TrackKind::Video && starts_keyframe(source, at + 8, size);
            stream.push(at + 8, size, key)?;
        }
        at += 8 + size + (size & 1);
    }
    Ok(())
}

/// Takes the samples from `idx1`. `false` when its offsets point nowhere sensible.
fn read_index<R: Read + Seek>(
    source: &mut Source<R>,
    index: &[u8],
    movie: u64,
    streams: &mut [Option<Stream>],
) -> Result<bool, RemuxError> {
    let Some(first) = index.get(..16) else {
        return Ok(false);
    };
    // Offsets count from the `movi` tag, or in some files from the start of the file.
    let offset = le(first, 8, 4)?;
    let Some(base) = [movie, 0]
        .into_iter()
        .find(|base| chunk_header(source, base + offset).is_ok_and(|(id, _)| id == first[..4]))
    else {
        return Ok(false);
    };
    for entry in index.as_chunks::<16>().0.iter().take(MAX_CHUNKS) {
        let Some(stream) = stream_of(&entry[..4])
            .and_then(|number| streams.get_mut(number))
            .and_then(Option::as_mut)
        else {
            continue;
        };
        let (flags, offset, size) = (le(entry, 4, 4)?, le(entry, 8, 4)?, le(entry, 12, 4)?);
        let data = base + offset + 8;
        if data + size > source.len() {
            break;
        }
        stream.push(data, size, flags & 0x10 != 0)?;
    }
    Ok(true)
}

pub(super) fn open<R: Read + Seek>(source: &mut Source<R>) -> Result<Opened, RemuxError> {
    let mut streams: Vec<Option<Stream>> = Vec::new();
    let mut movies = Vec::new();
    let mut index = None;
    let mut riff = 0_u64;
    // The first RIFF holds the header; OpenDML files continue in `AVIX` ones.
    for _ in 0..1024 {
        if riff + 12 > source.len() {
            break;
        }
        let (id, size) = chunk_header(source, riff)?;
        if &id != b"RIFF" {
            break;
        }
        let end = (riff + 8 + size).min(source.len());
        let mut at = riff + 12;
        for _ in 0..1024 {
            if at + 8 > end {
                break;
            }
            let (id, size) = chunk_header(source, at)?;
            if &id == b"LIST" && at + 12 <= end {
                let mut kind = [0; 4];
                source.read_at(at + 8, &mut kind)?;
                if &kind == b"hdrl" && streams.is_empty() {
                    let header = source.bytes(at + 12, size.saturating_sub(4), MAX_HEADER_BYTES)?;
                    for (_, list) in chunks(&header)
                        .filter(|(kind, body)| *kind == b"LIST" && body.starts_with(b"strl"))
                        .take(MAX_TRACKS)
                    {
                        let number = streams.len() as u32;
                        streams.push(read_stream(&list[4..], number + 1)?);
                    }
                } else if &kind == b"movi" {
                    movies.push((at + 8, (at + 8 + size).min(end)));
                }
            } else if &id == b"idx1" && riff == 0 {
                let length = size.min(end - at - 8);
                index = Some(source.bytes(at + 8, length, MAX_INDEX_BYTES)?);
            }
            at += 8 + size + (size & 1);
        }
        riff += 8 + size + (size & 1);
    }
    let first = *movies.first().ok_or(DAMAGED)?;
    let indexed = match &index {
        Some(index) => read_index(source, index, first.0, &mut streams)?,
        None => false,
    };
    let mut seen = 0;
    for (number, (start, end)) in movies.iter().enumerate() {
        if number > 0 || !indexed {
            walk_movie(source, start + 4, *end, &mut streams, &mut seen)?;
        }
    }

    let mut tracks = Vec::new();
    let mut tables = Vec::new();
    let mut duration = 0;
    for mut stream in streams.into_iter().flatten() {
        let head = match stream.samples.first() {
            Some(sample) => source.bytes(
                sample.offset,
                u64::from(sample.length).min(64 * 1024),
                64 * 1024,
            )?,
            None => Vec::new(),
        };
        let config = &mut stream.track.config;
        if stream.track.codec == Codec::H264 && config.private.first() != Some(&1) {
            // Start codes instead of lengths: the parameter sets are in the stream.
            config.annex_b = true;
            config.private = codec::avc_config(&config.private)
                .or_else(|| codec::avc_config(&head))
                .unwrap_or_default();
        }
        let first = if config.split_frames {
            codec::split_frames(&stream.track.codec, &head)
                .into_iter()
                .next()
                .unwrap_or_default()
        } else {
            head
        };
        stream.track.codec_string = codec::describe(&stream.track.codec, config, &first);
        // AVI stores no display times, so frames can only be shown in stored order.
        if config.annex_b && reorders(source, &stream.samples)? {
            stream.track.codec = Codec::Other("H.264 with B-frames in AVI".to_owned());
            stream.track.codec_string = None;
        }
        duration = duration.max(stream.samples.last().map_or(0, |sample| sample.pts));
        tables.push(TableTrack {
            id: stream.track.id,
            kind: stream.track.kind,
            samples: stream.samples,
        });
        tracks.push(stream.track);
    }
    if let Some(track) = tracks
        .iter_mut()
        .find(|track| track.kind == TrackKind::Audio)
    {
        track.default = true;
    }
    let index = table::Index { tracks: tables };
    let starts = index.starts();
    Ok(Opened {
        index: super::Index::Avi(index),
        tracks,
        duration,
        starts,
    })
}
