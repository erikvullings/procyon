//! Writing fragmented MP4: one initialization segment and self-contained `moof`+`mdat` media
//! segments.

use super::codec::{self, Codec};
use super::{Sample, Track, TrackKind};

const VIDEO_TIMESCALE: u32 = 90_000;
const KEY_FLAGS: u32 = 0x0200_0000;
const OTHER_FLAGS: u32 = 0x0101_0000;

fn boxed(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 8);
    out.extend_from_slice(&((payload.len() + 8) as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(payload);
    out
}

fn full(kind: &[u8; 4], version: u8, flags: u32, payload: &[u8]) -> Vec<u8> {
    let mut body = ((u32::from(version) << 24) | flags).to_be_bytes().to_vec();
    body.extend_from_slice(payload);
    boxed(kind, &body)
}

fn words(values: &[u32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_be_bytes())
        .collect()
}

fn timescale(track: &Track) -> u32 {
    match track.kind {
        TrackKind::Audio if track.config.sample_rate > 0 => track.config.sample_rate,
        _ => VIDEO_TIMESCALE,
    }
}

/// Nanoseconds in units of `scale`, rounded.
fn ticks(nanos: i64, scale: u32) -> i64 {
    let value = i128::from(nanos) * i128::from(scale);
    let half = if value < 0 { -500_000_000 } else { 500_000_000 };
    ((value + half) / 1_000_000_000) as i64
}

const MATRIX: [u32; 9] = [0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000];

fn descriptor(tag: u8, payload: &[u8]) -> Vec<u8> {
    // Payloads here are codec configurations of a few dozen bytes.
    let mut out = vec![tag, payload.len().min(127) as u8];
    out.extend_from_slice(&payload[..payload.len().min(127)]);
    out
}

fn esds(object_type: u8, config: &[u8]) -> Vec<u8> {
    let mut decoder = vec![object_type, 0x15, 0, 0, 0];
    decoder.extend_from_slice(&[0; 8]);
    if !config.is_empty() {
        decoder.extend(descriptor(0x05, config));
    }
    let mut es = vec![0, 0, 0];
    es.extend(descriptor(0x04, &decoder));
    es.extend(descriptor(0x06, &[2]));
    full(b"esds", 0, 0, &descriptor(0x03, &es))
}

fn dops(head: &[u8]) -> Vec<u8> {
    // OpusHead is little-endian, dOps big-endian.
    let mut out = vec![0, head[9]];
    out.extend_from_slice(&[head[11], head[10]]);
    out.extend_from_slice(&[head[15], head[14], head[13], head[12]]);
    out.extend_from_slice(&[head[17], head[16]]);
    out.extend_from_slice(&head[18..]);
    boxed(b"dOps", &out)
}

fn sample_entry(track: &Track) -> Vec<u8> {
    let config = &track.config;
    let mut entry = vec![0; 6];
    entry.extend_from_slice(&[0, 1]); // data reference
    if track.kind == TrackKind::Video {
        entry.extend_from_slice(&[0; 16]);
        entry.extend_from_slice(&config.width.to_be_bytes());
        entry.extend_from_slice(&config.height.to_be_bytes());
        entry.extend(words(&[0x0048_0000, 0x0048_0000, 0]));
        entry.extend_from_slice(&[0, 1]);
        entry.extend_from_slice(&[0; 32]);
        entry.extend_from_slice(&[0, 24, 0xFF, 0xFF]);
        let (kind, inner) = match track.codec {
            Codec::Hevc => (b"hvc1", boxed(b"hvcC", &config.private)),
            Codec::Vp9 => (b"vp09", boxed(b"vpcC", &config.private)),
            Codec::Av1 => (b"av01", boxed(b"av1C", &config.private)),
            _ => (b"avc1", boxed(b"avcC", &config.private)),
        };
        entry.extend(inner);
        return boxed(kind, &entry);
    }
    entry.extend_from_slice(&[0; 8]);
    entry.extend_from_slice(&config.channels.to_be_bytes());
    entry.extend_from_slice(&[0, 16, 0, 0, 0, 0]);
    // The rate is 16.16 fixed point; higher rates are carried by the codec configuration.
    entry.extend(words(&[config.sample_rate.min(0xFFFF) << 16]));
    let (kind, inner) = match track.codec {
        Codec::Opus => (b"Opus", dops(&config.private)),
        Codec::Ac3 => (b"ac-3", boxed(b"dac3", &config.private)),
        Codec::Eac3 => (b"ec-3", boxed(b"dec3", &config.private)),
        Codec::Flac => (b"fLaC", full(b"dfLa", 0, 0, &config.private)),
        Codec::Mp3 => (b"mp4a", esds(0x6B, &[])),
        _ => (b"mp4a", esds(0x40, &config.private)),
    };
    entry.extend(inner);
    boxed(kind, &entry)
}

fn trak(track: &Track, id: u32) -> Vec<u8> {
    let video = track.kind == TrackKind::Video;
    let mut header = words(&[0, 0, id, 0, 0, 0, 0]);
    header.extend_from_slice(&[0, 0, 0, 0]);
    header.extend_from_slice(if video { &[0, 0] } else { &[1, 0] });
    header.extend_from_slice(&[0, 0]);
    header.extend(words(&MATRIX));
    header.extend(words(&[
        u32::from(track.config.width) << 16,
        u32::from(track.config.height) << 16,
    ]));
    let mut media_header = words(&[0, 0, timescale(track), 0]);
    media_header.extend_from_slice(&[0x55, 0xC4, 0, 0]);
    let mut handler = words(&[0]);
    handler.extend_from_slice(if video { b"vide" } else { b"soun" });
    handler.extend_from_slice(&[0; 13]);
    let media_type = if video {
        full(b"vmhd", 0, 1, &[0; 8])
    } else {
        full(b"smhd", 0, 0, &[0; 4])
    };
    let url = full(b"url ", 0, 1, &[]);
    let dref = full(b"dref", 0, 0, &[words(&[1]), url].concat());
    let stbl = [
        full(b"stsd", 0, 0, &[words(&[1]), sample_entry(track)].concat()),
        full(b"stts", 0, 0, &words(&[0])),
        full(b"stsc", 0, 0, &words(&[0])),
        full(b"stsz", 0, 0, &words(&[0, 0])),
        full(b"stco", 0, 0, &words(&[0])),
    ]
    .concat();
    let minf = [media_type, boxed(b"dinf", &dref), boxed(b"stbl", &stbl)].concat();
    let mdia = [
        full(b"mdhd", 0, 0, &media_header),
        full(b"hdlr", 0, 0, &handler),
        boxed(b"minf", &minf),
    ]
    .concat();
    boxed(
        b"trak",
        &[full(b"tkhd", 0, 7, &header), boxed(b"mdia", &mdia)].concat(),
    )
}

/// `ftyp` and `moov` for `tracks`; track ids are their positions, from 1.
pub(super) fn init_segment(tracks: &[Track]) -> Vec<u8> {
    let mut header = words(&[0, 0, 1000, 0, 0x0001_0000]);
    header.extend_from_slice(&[1, 0, 0, 0]);
    header.extend_from_slice(&[0; 8]);
    header.extend(words(&MATRIX));
    header.extend_from_slice(&[0; 24]);
    header.extend(words(&[tracks.len() as u32 + 1]));
    let mut movie = full(b"mvhd", 0, 0, &header);
    let mut extends = Vec::new();
    for (id, track) in (1..).zip(tracks) {
        movie.extend(trak(track, id));
        extends.extend(full(b"trex", 0, 0, &words(&[id, 1, 0, 0, 0])));
    }
    movie.extend(boxed(b"mvex", &extends));
    let mut out = boxed(b"ftyp", b"iso5\0\0\x02\0iso5iso6mp41");
    out.extend(boxed(b"moov", &movie));
    out
}

struct Entry {
    duration: u32,
    flags: u32,
    composition: i32,
}

/// The samples of one track in one fragment.
pub(super) struct Run {
    decode_time: u64,
    entries: Vec<Entry>,
    payloads: Vec<Vec<u8>>,
}

impl Run {
    /// Coded frames as the container delivers them, in decode order.
    pub(super) fn new(track: &Track, samples: &[Sample], payloads: Vec<Vec<u8>>) -> Self {
        if track.kind == TrackKind::Audio {
            let start = samples.first().map_or(0, |sample| sample.pts);
            return Self::audio(track, start, payloads);
        }
        let scale = timescale(track);
        // Without stored decode times, frames are decoded at the sorted presentation times.
        let mut order: Vec<i64> = samples
            .iter()
            .map(|sample| sample.dts.unwrap_or(sample.pts))
            .collect();
        if samples.iter().any(|sample| sample.dts.is_none()) {
            order.sort_unstable();
        }
        let times: Vec<i64> = order.iter().map(|time| ticks(*time, scale)).collect();
        let mut previous = i64::from(scale / 25);
        let entries = samples
            .iter()
            .enumerate()
            .map(|(at, sample)| {
                let duration = match times.get(at + 1) {
                    Some(next) => (next - times[at]).max(0),
                    None if sample.duration > 0 => ticks(sample.duration, scale),
                    None => previous,
                };
                previous = duration;
                Entry {
                    duration: duration.clamp(0, i64::from(u32::MAX)) as u32,
                    flags: if sample.key { KEY_FLAGS } else { OTHER_FLAGS },
                    composition: (ticks(sample.pts, scale) - times[at])
                        .clamp(i64::from(i32::MIN), i64::from(i32::MAX))
                        as i32,
                }
            })
            .collect();
        Self {
            decode_time: times.first().copied().unwrap_or(0).max(0) as u64,
            entries,
            payloads,
        }
    }

    /// Audio frames that follow each other from `start` nanoseconds: their exact durations come
    /// from the codec, so container rounding leaves no gaps.
    pub(super) fn audio(track: &Track, start: i64, payloads: Vec<Vec<u8>>) -> Self {
        let entries = payloads
            .iter()
            .map(|payload| {
                let duration = match track.config.frame_samples {
                    0 if track.codec == Codec::Opus => codec::opus_samples(payload),
                    0 => 4096,
                    samples => samples,
                };
                Entry {
                    duration,
                    flags: KEY_FLAGS,
                    composition: 0,
                }
            })
            .collect();
        Self {
            decode_time: ticks(start, timescale(track)).max(0) as u64,
            entries,
            payloads,
        }
    }

    /// Audio stored as a byte stream in chunks (AVI).
    pub(super) fn from_stream(track: &Track, samples: &[Sample], stream: &[u8]) -> Self {
        let start = samples.first().map_or(0, |sample| sample.pts);
        Self::audio(track, start, codec::split_frames(&track.codec, stream))
    }
}

fn traf(id: u32, run: &Run, data_offset: u32) -> Vec<u8> {
    let mut trun = words(&[run.entries.len() as u32, data_offset]);
    for (entry, payload) in run.entries.iter().zip(&run.payloads) {
        trun.extend(words(&[entry.duration, payload.len() as u32, entry.flags]));
        trun.extend_from_slice(&entry.composition.to_be_bytes());
    }
    let inner = [
        full(b"tfhd", 0, 0x02_0000, &words(&[id])),
        full(b"tfdt", 1, 0, &run.decode_time.to_be_bytes()),
        full(b"trun", 1, 0x0F01, &trun),
    ]
    .concat();
    boxed(b"traf", &inner)
}

fn moof(sequence: u32, runs: &[Run], offsets: &[u32]) -> Vec<u8> {
    let mut inner = full(b"mfhd", 0, 0, &words(&[sequence]));
    for ((id, run), offset) in (1..).zip(runs).zip(offsets) {
        inner.extend(traf(id, run, *offset));
    }
    boxed(b"moof", &inner)
}

/// `moof` and `mdat` holding `runs`, in the track order of the initialization segment.
pub(super) fn media_segment(sequence: u32, runs: &[Run]) -> Vec<u8> {
    let sizes: Vec<usize> = runs
        .iter()
        .map(|run| run.payloads.iter().map(Vec::len).sum())
        .collect();
    let head = moof(sequence, runs, &vec![0; runs.len()]).len() + 8;
    let mut offset = head;
    let offsets: Vec<u32> = sizes
        .iter()
        .map(|size| {
            let at = offset as u32;
            offset += size;
            at
        })
        .collect();
    let mut out = moof(sequence, runs, &offsets);
    let total: usize = sizes.iter().sum();
    out.reserve(total + 8);
    out.extend_from_slice(&((total + 8) as u32).to_be_bytes());
    out.extend_from_slice(b"mdat");
    for payload in runs.iter().flat_map(|run| &run.payloads) {
        out.extend_from_slice(payload);
    }
    out
}
