//! Matroska and WebM: tracks, cues and the blocks of clusters.

use std::io::{Read, Seek};
use std::sync::Arc;

use super::codec::{self, Codec, TrackConfig};
use super::source::{Source, be};
use super::subtitle::{self, MAX_CUES, SubtitleFormat};
use super::{
    Cue, MAX_FRAGMENT_SAMPLES, MAX_TRACKS, Opened, RemuxError, Sample, Track, TrackKind,
    fragment_starts,
};

const SEGMENT: u32 = 0x1853_8067;
const SEEK_HEAD: u32 = 0x114D_9B74;
const INFO: u32 = 0x1549_A966;
const TRACKS: u32 = 0x1654_AE6B;
const CUES: u32 = 0x1C53_BB6B;
const CLUSTER: u32 = 0x1F43_B675;
const TIMESTAMP: u32 = 0xE7;
const SIMPLE_BLOCK: u32 = 0xA3;
const BLOCK_GROUP: u32 = 0xA0;
const BLOCK: u32 = 0xA1;
const BLOCK_DURATION: u32 = 0x9B;
const REFERENCE_BLOCK: u32 = 0xFB;

const MAX_TRACKS_BYTES: u64 = 8 * 1024 * 1024;
const MAX_CUES_BYTES: u64 = 32 * 1024 * 1024;
const MAX_SMALL_BYTES: u64 = 1024 * 1024;
/// Most level-one elements walked (clusters of a very long file).
const MAX_CLUSTERS: usize = 500_000;
/// Most elements of one cluster.
const MAX_CLUSTER_ELEMENTS: usize = 200_000;
/// Clusters looked through for the first frame of each track.
const PROBE_CLUSTERS: usize = 8;
/// Longest inflated subtitle line.
const MAX_INFLATED_BYTES: u64 = 64 * 1024;
const DAMAGED: RemuxError = RemuxError::Malformed("the Matroska structure is inconsistent");

#[derive(Debug, Clone, Copy)]
struct Element {
    id: u32,
    data: u64,
    /// `None` for an element of unknown size.
    size: Option<u64>,
}

/// A variable-length number and its width; the marker bit stays when `keep`.
fn vint(bytes: &[u8], keep: bool) -> Option<(u64, usize)> {
    let first = *bytes.first()?;
    let width = first.leading_zeros() as usize + 1;
    if width > 8 {
        return None;
    }
    let rest = bytes.get(1..width)?;
    let head = if keep {
        u64::from(first)
    } else {
        u64::from(first) & (0xFF >> width)
    };
    let value = rest.iter().fold(head, |v, b| v << 8 | u64::from(*b));
    Some((value, width))
}

fn parse_header(bytes: &[u8]) -> Option<(u32, Option<u64>, usize)> {
    let (id, id_width) = vint(bytes, true)?;
    if id_width > 4 {
        return None;
    }
    let (size, size_width) = vint(bytes.get(id_width..)?, false)?;
    let unknown = size == (1_u64 << (7 * size_width)) - 1;
    Some((
        u32::try_from(id).ok()?,
        (!unknown).then_some(size),
        id_width + size_width,
    ))
}

fn element<R: Read + Seek>(source: &mut Source<R>, at: u64) -> Result<Element, RemuxError> {
    let mut head = [0; 12];
    let available = source.len().saturating_sub(at).min(12) as usize;
    source.read_at(at, &mut head[..available])?;
    let (id, size, width) = parse_header(&head[..available]).ok_or(DAMAGED)?;
    Ok(Element {
        id,
        data: at + width as u64,
        size,
    })
}

/// The elements filling `data`.
fn children(data: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    let mut rest = data;
    std::iter::from_fn(move || {
        let (id, size, width) = parse_header(rest)?;
        let size = usize::try_from(size?).ok()?;
        let body = rest.get(width..width.checked_add(size)?)?;
        rest = &rest[width + size..];
        Some((id, body))
    })
    .take(1_000_000)
}

fn child(data: &[u8], wanted: u32) -> Option<&[u8]> {
    children(data).find(|(id, _)| *id == wanted).map(|c| c.1)
}

fn uint(data: &[u8], wanted: u32) -> Option<u64> {
    child(data, wanted).map(be)
}

fn float(data: &[u8]) -> Option<f64> {
    match data.len() {
        4 => Some(f64::from(f32::from_be_bytes(data.try_into().ok()?))),
        8 => Some(f64::from_be_bytes(data.try_into().ok()?)),
        _ => None,
    }
}

fn string(data: &[u8], wanted: u32) -> Option<String> {
    let bytes = child(data, wanted)?;
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(256)]);
    let text = text.trim_end_matches('\0').trim();
    (!text.is_empty()).then(|| text.to_owned())
}

#[derive(Debug, Clone)]
struct MkvTrack {
    id: u32,
    video: bool,
    /// Nanoseconds per frame, when declared.
    default_duration: i64,
    /// Bytes stripped from the front of every frame.
    prefix: Arc<[u8]>,
    zlib: bool,
    encrypted: bool,
}

/// Reads one block; `false` stops the walk of the cluster.
type Visit<'a, R> = dyn FnMut(&mut Source<R>, Block) -> Result<bool, RemuxError> + 'a;

pub(super) struct Index {
    tracks: Vec<MkvTrack>,
    /// Nanoseconds per cluster time unit.
    scale: u64,
    /// File position of the first cluster of every fragment.
    positions: Vec<u64>,
    /// Where the clusters end.
    end: u64,
}

/// One block of a cluster.
struct Block {
    track: u32,
    /// Nanoseconds.
    time: i64,
    /// Nanoseconds; 0 when not stored.
    duration: i64,
    key: bool,
    /// Where the block's content starts and how long it is.
    data: u64,
    size: u64,
    flags: u8,
}

fn codec_of(id: &str) -> Codec {
    match id {
        "V_MPEG4/ISO/AVC" => Codec::H264,
        "V_MPEGH/ISO/HEVC" => Codec::Hevc,
        "V_VP9" => Codec::Vp9,
        "V_AV1" => Codec::Av1,
        "V_VP8" => Codec::Other("VP8".to_owned()),
        "V_MPEG2" => Codec::Other("MPEG-2".to_owned()),
        "A_OPUS" => Codec::Opus,
        "A_AC3" => Codec::Ac3,
        "A_EAC3" => Codec::Eac3,
        "A_MPEG/L3" => Codec::Mp3,
        "A_FLAC" => Codec::Flac,
        "A_VORBIS" => Codec::Other("Vorbis".to_owned()),
        "A_TRUEHD" => Codec::Other("TrueHD".to_owned()),
        "S_TEXT/UTF8" | "S_TEXT/ASCII" => Codec::Text(SubtitleFormat::Srt),
        "S_TEXT/ASS" | "S_TEXT/SSA" | "S_ASS" | "S_SSA" => Codec::Text(SubtitleFormat::Ass),
        "S_TEXT/WEBVTT" => Codec::Text(SubtitleFormat::Vtt),
        "S_HDMV/PGS" => Codec::Other("PGS".to_owned()),
        "S_VOBSUB" => Codec::Other("VobSub".to_owned()),
        other if other.starts_with("A_AAC") => Codec::Aac,
        other if other.starts_with("A_DTS") => Codec::Dts,
        other if other.starts_with("V_MPEG4/ISO") => Codec::Other("MPEG-4 Part 2".to_owned()),
        other => Codec::Other(other.to_owned()),
    }
}

fn read_track(entry: &[u8]) -> Option<(Track, MkvTrack)> {
    let id = u32::try_from(uint(entry, 0xD7)?).ok()?;
    let kind = match uint(entry, 0x83)? {
        1 => TrackKind::Video,
        2 => TrackKind::Audio,
        17 => TrackKind::Subtitle,
        _ => return None,
    };
    let codec = codec_of(&string(entry, 0x86)?);
    let mut config = TrackConfig {
        private: child(entry, 0x63A2)
            .filter(|private| private.len() as u64 <= MAX_SMALL_BYTES)
            .unwrap_or_default()
            .to_vec(),
        ..TrackConfig::default()
    };
    if let Some(video) = child(entry, 0xE0) {
        config.width = uint(video, 0xB0).unwrap_or(0).min(0xFFFF) as u16;
        config.height = uint(video, 0xBA).unwrap_or(0).min(0xFFFF) as u16;
    }
    if let Some(audio) = child(entry, 0xE1) {
        config.sample_rate = child(audio, 0xB5).and_then(float).unwrap_or(8000.0) as u32;
        config.channels = uint(audio, 0x9F).unwrap_or(1).min(64) as u16;
    }
    let (mut prefix, mut zlib, mut encrypted) = (Vec::new(), false, false);
    for (_, encoding) in child(entry, 0x6D80).into_iter().flat_map(children) {
        if child(encoding, 0x5035).is_some() {
            encrypted = true;
        } else if let Some(compression) = child(encoding, 0x5034) {
            match uint(compression, 0x4254).unwrap_or(0) {
                0 => zlib = true,
                3 => {
                    prefix = child(compression, 0x4255)
                        .filter(|settings| settings.len() <= 256)
                        .unwrap_or_default()
                        .to_vec();
                }
                _ => encrypted = true,
            }
        }
    }
    let language = string(entry, 0x22_B59D)
        .or_else(|| string(entry, 0x22_B59C))
        .filter(|language| language != "und");
    let track = Track {
        id,
        kind,
        codec,
        codec_string: None,
        language,
        name: string(entry, 0x536E),
        default: uint(entry, 0x88).unwrap_or(1) != 0,
        config,
    };
    let inner = MkvTrack {
        id,
        video: kind == TrackKind::Video,
        default_duration: uint(entry, 0x23_E383).unwrap_or(0).min(i64::MAX as u64) as i64,
        prefix: prefix.into(),
        zlib,
        encrypted,
    };
    Some((track, inner))
}

impl Index {
    fn nanos(&self, ticks: i64) -> i64 {
        ticks.saturating_mul(i64::try_from(self.scale).unwrap_or(1_000_000))
    }

    /// Calls `visit` for every block of the cluster at `at`; returns where the cluster ends.
    fn cluster<R: Read + Seek>(
        &self,
        source: &mut Source<R>,
        at: u64,
        visit: &mut Visit<'_, R>,
    ) -> Result<u64, RemuxError> {
        let cluster = element(source, at)?;
        let end = cluster
            .size
            .map_or(source.len(), |size| cluster.data.saturating_add(size))
            .min(source.len());
        if cluster.id != CLUSTER {
            return Ok(end);
        }
        let mut position = cluster.data;
        let mut timestamp = 0_i64;
        for _ in 0..MAX_CLUSTER_ELEMENTS {
            if position + 2 > end {
                return Ok(end);
            }
            let found = element(source, position)?;
            // An unknown-sized cluster ends where the next level-one element begins.
            if cluster.size.is_none() && matches!(found.id, CLUSTER | CUES | TRACKS | INFO) {
                return Ok(position);
            }
            let size = found.size.ok_or(DAMAGED)?;
            let next = found.data.checked_add(size).ok_or(DAMAGED)?;
            if next > end {
                // A file cut off mid-block still plays up to there.
                return Ok(end);
            }
            let block = match found.id {
                TIMESTAMP => {
                    let bytes = source.bytes(found.data, size, 8)?;
                    timestamp = i64::try_from(be(&bytes)).map_err(|_| DAMAGED)?;
                    None
                }
                SIMPLE_BLOCK => self.block(source, found.data, size, timestamp)?,
                BLOCK_GROUP => self.group(source, found.data, next, timestamp)?,
                _ => None,
            };
            if let Some(block) = block
                && !visit(source, block)?
            {
                return Ok(end);
            }
            position = next;
        }
        Err(RemuxError::TooLarge)
    }

    fn block<R: Read + Seek>(
        &self,
        source: &mut Source<R>,
        data: u64,
        size: u64,
        cluster_time: i64,
    ) -> Result<Option<Block>, RemuxError> {
        let mut head = [0; 11];
        let available = size.min(11) as usize;
        source.read_at(data, &mut head[..available])?;
        let Some((track, width)) = vint(&head[..available], false) else {
            return Ok(None);
        };
        let Some(rest) = head[..available].get(width..width + 3) else {
            return Ok(None);
        };
        let relative = i16::from_be_bytes([rest[0], rest[1]]);
        Ok(Some(Block {
            track: u32::try_from(track).map_err(|_| DAMAGED)?,
            time: self.nanos(cluster_time.saturating_add(i64::from(relative))),
            duration: 0,
            key: rest[2] & 0x80 != 0,
            data: data + width as u64 + 3,
            size: size - width as u64 - 3,
            flags: rest[2],
        }))
    }

    fn group<R: Read + Seek>(
        &self,
        source: &mut Source<R>,
        mut at: u64,
        end: u64,
        cluster_time: i64,
    ) -> Result<Option<Block>, RemuxError> {
        let (mut block, mut duration, mut referenced) = (None, 0, false);
        for _ in 0..64 {
            if at + 2 > end {
                break;
            }
            let found = element(source, at)?;
            let size = found.size.ok_or(DAMAGED)?;
            let next = found.data.checked_add(size).ok_or(DAMAGED)?;
            if next > end {
                break;
            }
            match found.id {
                BLOCK => block = self.block(source, found.data, size, cluster_time)?,
                BLOCK_DURATION => {
                    let bytes = source.bytes(found.data, size, 8)?;
                    duration = self.nanos(i64::try_from(be(&bytes)).unwrap_or(0));
                }
                REFERENCE_BLOCK => referenced = true,
                _ => {}
            }
            at = next;
        }
        Ok(block.map(|block| Block {
            key: !referenced,
            duration,
            ..block
        }))
    }

    /// The frames of `block`, undoing the lacing.
    fn frames<R: Read + Seek>(
        &self,
        source: &mut Source<R>,
        block: &Block,
        track: &MkvTrack,
    ) -> Result<Vec<Sample>, RemuxError> {
        let lacing = block.flags >> 1 & 3;
        let mut sizes = Vec::new();
        let mut at = 0_usize;
        if lacing == 0 {
            sizes.push(block.size);
        } else {
            // At most 256 frames, whose sizes take a few bytes each.
            let mut head = vec![0; block.size.min(4096) as usize];
            source.read_at(block.data, &mut head)?;
            let count = usize::from(*head.first().ok_or(DAMAGED)?) + 1;
            at = 1;
            match lacing {
                // Fixed size.
                2 => {
                    let each = (block.size - 1) / count as u64;
                    sizes = vec![each; count];
                }
                // Xiph: runs of 255.
                1 => {
                    for _ in 1..count {
                        let mut size = 0_u64;
                        loop {
                            let byte = *head.get(at).ok_or(DAMAGED)?;
                            at += 1;
                            size += u64::from(byte);
                            if byte != 255 {
                                break;
                            }
                        }
                        sizes.push(size);
                    }
                }
                // EBML: a size, then signed differences.
                _ => {
                    let mut size = 0_i64;
                    for frame in 1..count {
                        let (value, width) = head
                            .get(at..)
                            .and_then(|rest| vint(rest, false))
                            .ok_or(DAMAGED)?;
                        at += width;
                        let value = i64::try_from(value).map_err(|_| DAMAGED)?;
                        size = if frame == 1 {
                            value
                        } else {
                            size + value - ((1_i64 << (7 * width - 1)) - 1)
                        };
                        sizes.push(u64::try_from(size).map_err(|_| DAMAGED)?);
                    }
                }
            }
            if lacing != 2 {
                let used = sizes.iter().sum::<u64>() + at as u64;
                sizes.push(block.size.checked_sub(used).ok_or(DAMAGED)?);
            }
        }
        let mut offset = block.data + at as u64;
        let end = block.data + block.size;
        let mut samples = Vec::with_capacity(sizes.len());
        for (number, size) in sizes.iter().enumerate() {
            if offset.checked_add(*size).is_none_or(|next| next > end) {
                return Err(DAMAGED);
            }
            samples.push(Sample {
                pts: block
                    .time
                    .saturating_add(track.default_duration.saturating_mul(number as i64)),
                dts: None,
                duration: if block.duration > 0 {
                    block.duration
                } else {
                    track.default_duration
                },
                key: block.key,
                offset,
                length: u32::try_from(*size).map_err(|_| RemuxError::TooLarge)?,
                prefix: track.prefix.clone(),
            });
            offset += size;
        }
        Ok(samples)
    }

    fn track(&self, id: u32) -> Result<&MkvTrack, RemuxError> {
        self.tracks
            .iter()
            .find(|track| track.id == id && !track.encrypted)
            .ok_or(RemuxError::NotAvailable)
    }

    pub(super) fn fragment<R: Read + Seek>(
        &self,
        source: &mut Source<R>,
        number: usize,
        ids: &[u32],
    ) -> Result<Vec<Vec<Sample>>, RemuxError> {
        let tracks = ids
            .iter()
            .map(|id| self.track(*id))
            .collect::<Result<Vec<_>, _>>()?;
        let mut samples: Vec<Vec<Sample>> = vec![Vec::new(); ids.len()];
        let mut at = *self.positions.get(number).ok_or(RemuxError::NotAvailable)?;
        let end = self.positions.get(number + 1).copied().unwrap_or(self.end);
        let mut count = 0;
        for _ in 0..MAX_CLUSTERS {
            if at + 8 > end {
                break;
            }
            let next = self.cluster(source, at, &mut |source, block| {
                let Some(slot) = ids.iter().position(|id| *id == block.track) else {
                    return Ok(true);
                };
                let frames = self.frames(source, &block, tracks[slot])?;
                count += frames.len();
                if count > MAX_FRAGMENT_SAMPLES {
                    return Err(RemuxError::TooLarge);
                }
                samples[slot].extend(frames);
                Ok(true)
            })?;
            if next <= at {
                return Err(DAMAGED);
            }
            at = next;
        }
        Ok(samples)
    }

    /// Every line of subtitle track `id`.
    pub(super) fn subtitles<R: Read + Seek>(
        &self,
        source: &mut Source<R>,
        id: u32,
        format: SubtitleFormat,
    ) -> Result<Vec<Cue>, RemuxError> {
        let track = self.track(id)?;
        let mut cues: Vec<Cue> = Vec::new();
        let mut at = *self.positions.first().ok_or(RemuxError::NotAvailable)?;
        for _ in 0..MAX_CLUSTERS {
            if at + 8 > self.end || cues.len() >= MAX_CUES {
                break;
            }
            let next = self.cluster(source, at, &mut |source, block| {
                if block.track != id {
                    return Ok(true);
                }
                for sample in self.frames(source, &block, track)? {
                    let mut data = sample.prefix.to_vec();
                    data.extend(source.bytes(
                        sample.offset,
                        u64::from(sample.length),
                        MAX_INFLATED_BYTES,
                    )?);
                    if track.zlib {
                        data = inflate(&data)?;
                    }
                    let text = String::from_utf8_lossy(&data);
                    let text = match format {
                        // ReadOrder, Layer, Style, Name, three margins, Effect, Text.
                        SubtitleFormat::Ass => {
                            subtitle::ass_text(text.splitn(9, ',').nth(8).unwrap_or_default())
                        }
                        _ => text.into_owned(),
                    };
                    let start_ms = (sample.pts.max(0) / 1_000_000) as u64;
                    let length = match sample.duration {
                        0 => 3000,
                        duration => (duration.max(0) / 1_000_000) as u64,
                    };
                    cues.push(Cue {
                        start_ms,
                        end_ms: start_ms.saturating_add(length),
                        text,
                    });
                }
                Ok(cues.len() < MAX_CUES)
            })?;
            if next <= at {
                return Err(DAMAGED);
            }
            at = next;
        }
        Ok(cues)
    }
}

fn inflate(data: &[u8]) -> Result<Vec<u8>, RemuxError> {
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(data)
        .take(MAX_INFLATED_BYTES)
        .read_to_end(&mut out)
        .map_err(|_| DAMAGED)?;
    Ok(out)
}

/// The positions of the level-one elements the segment's `SeekHead` names.
fn seek_positions(head: &[u8], segment: u64, wanted: u32) -> Option<u64> {
    children(head)
        .filter(|(id, _)| *id == 0x4DBB)
        .find(|(_, seek)| uint(seek, 0x53AB) == Some(u64::from(wanted)))
        .and_then(|(_, seek)| segment.checked_add(uint(seek, 0x53AC)?))
}

fn body<R: Read + Seek>(
    source: &mut Source<R>,
    found: Element,
    max: u64,
) -> Result<Vec<u8>, RemuxError> {
    source.bytes(found.data, found.size.ok_or(DAMAGED)?, max)
}

pub(super) fn open<R: Read + Seek>(source: &mut Source<R>) -> Result<Opened, RemuxError> {
    let header = element(source, 0)?;
    let segment = element(source, header.data + header.size.ok_or(DAMAGED)?)?;
    if segment.id != SEGMENT {
        return Err(DAMAGED);
    }
    let end = segment
        .size
        .map_or(source.len(), |size| segment.data.saturating_add(size))
        .min(source.len());

    let (mut seek_head, mut info, mut entries, mut cues) = (Vec::new(), None, None, None);
    let mut at = segment.data;
    let mut first_cluster = None;
    for _ in 0..256 {
        if at + 2 > end {
            break;
        }
        let found = element(source, at)?;
        match found.id {
            CLUSTER => {
                first_cluster = Some(at);
                break;
            }
            SEEK_HEAD => seek_head = body(source, found, MAX_SMALL_BYTES)?,
            INFO => info = Some(body(source, found, MAX_SMALL_BYTES)?),
            TRACKS => entries = Some(body(source, found, MAX_TRACKS_BYTES)?),
            CUES => cues = Some(body(source, found, MAX_CUES_BYTES)?),
            _ => {}
        }
        at = found
            .size
            .and_then(|size| found.data.checked_add(size))
            .ok_or(DAMAGED)?;
    }
    let first_cluster = first_cluster.ok_or(RemuxError::Malformed("there is no media data"))?;
    let named = |source: &mut Source<R>, id: u32, max: u64| -> Option<Vec<u8>> {
        let position = seek_positions(&seek_head, segment.data, id)?;
        let found = element(source, position)
            .ok()
            .filter(|found| found.id == id)?;
        body(source, found, max).ok()
    };
    let info = info
        .or_else(|| named(source, INFO, MAX_SMALL_BYTES))
        .unwrap_or_default();
    let entries = entries
        .or_else(|| named(source, TRACKS, MAX_TRACKS_BYTES))
        .ok_or(RemuxError::Malformed("there are no tracks"))?;
    let cues = cues.or_else(|| named(source, CUES, MAX_CUES_BYTES));

    let scale = uint(&info, 0x2A_D7B1)
        .filter(|scale| (1..=1_000_000_000).contains(scale))
        .unwrap_or(1_000_000);
    let duration = child(&info, 0x4489)
        .and_then(float)
        .map_or(0, |ticks| (ticks * scale as f64) as i64);

    let (mut tracks, mut inner): (Vec<Track>, Vec<MkvTrack>) = children(&entries)
        .filter(|(id, _)| *id == 0xAE)
        .filter_map(|(_, entry)| read_track(entry))
        .take(MAX_TRACKS)
        .unzip();
    // A track listed twice would be fragmented twice.
    let mut seen = std::collections::BTreeSet::new();
    tracks.retain(|track| seen.insert(track.id));
    seen.clear();
    inner.retain(|track| seen.insert(track.id));

    let mut index = Index {
        tracks: inner,
        scale,
        positions: Vec::new(),
        end,
    };
    probe(source, &index, &mut tracks, first_cluster)?;

    let video = index.tracks.iter().find(|track| track.video).map(|t| t.id);
    let mut points = cues
        .map(|cues| cue_points(&cues, &index, segment.data, video))
        .unwrap_or_default();
    if points.is_empty() {
        points = scan_clusters(source, &index, first_cluster, video)?;
    }
    points.sort_unstable();
    points.retain(|(position, _)| *position >= first_cluster && *position < end);
    points.dedup_by_key(|(position, _)| *position);
    let mut starts = fragment_starts(points.iter().map(|(_, time)| *time));
    let mut positions = Vec::with_capacity(starts.len());
    let mut remaining = points.iter();
    for start in &starts {
        if let Some((position, _)) = remaining.find(|(_, time)| time >= start) {
            positions.push(*position);
        }
    }
    starts.truncate(positions.len());
    // Whatever precedes the first cue belongs to the first fragment.
    match positions.first_mut() {
        Some(position) => *position = first_cluster,
        None => {
            starts.push(0);
            positions.push(first_cluster);
        }
    }
    index.positions = positions;
    Ok(Opened {
        index: super::Index::Matroska(index),
        tracks,
        duration,
        starts,
    })
}

/// Names each track for `MediaSource`, reading the first frame of those that need it.
fn probe<R: Read + Seek>(
    source: &mut Source<R>,
    index: &Index,
    tracks: &mut [Track],
    first_cluster: u64,
) -> Result<(), RemuxError> {
    let mut firsts: Vec<(u32, Option<Vec<u8>>)> = tracks
        .iter()
        .filter(|track| {
            matches!(
                track.codec,
                Codec::Ac3 | Codec::Eac3 | Codec::Mp3 | Codec::Vp9 | Codec::Dts
            )
        })
        .map(|track| (track.id, None))
        .collect();
    let mut at = first_cluster;
    for _ in 0..PROBE_CLUSTERS {
        if firsts.iter().all(|(_, frame)| frame.is_some()) || at + 8 > index.end {
            break;
        }
        let next = index.cluster(source, at, &mut |source, block| {
            let Some((id, frame)) = firsts
                .iter_mut()
                .find(|(id, frame)| *id == block.track && frame.is_none())
            else {
                return Ok(true);
            };
            let Ok(track) = index.track(*id) else {
                return Ok(true);
            };
            if let Some(sample) = index.frames(source, &block, track)?.first() {
                let mut data = sample.prefix.to_vec();
                let length = u64::from(sample.length.min(4096));
                data.extend(source.bytes(sample.offset, length, 4096)?);
                *frame = Some(data);
            }
            Ok(firsts.iter().any(|(_, frame)| frame.is_none()))
        })?;
        if next <= at {
            break;
        }
        at = next;
    }
    for track in tracks {
        if index.track(track.id).is_err() {
            continue;
        }
        let first = firsts
            .iter()
            .find(|(id, _)| *id == track.id)
            .and_then(|(_, frame)| frame.as_deref())
            .unwrap_or_default();
        track.codec_string = codec::describe(&track.codec, &mut track.config, first);
    }
    Ok(())
}

/// `(cluster position, time)` of the cues of the video track (or of any, without one).
fn cue_points(cues: &[u8], index: &Index, segment: u64, video: Option<u32>) -> Vec<(u64, i64)> {
    children(cues)
        .filter(|(id, _)| *id == 0xBB)
        .take(MAX_CLUSTERS)
        .filter_map(|(_, point)| {
            let time = index.nanos(i64::try_from(uint(point, 0xB3)?).ok()?);
            let position = children(point)
                .filter(|(id, _)| *id == 0xB7)
                .find(|(_, at)| video.is_none_or(|video| uint(at, 0xF7) == Some(u64::from(video))))
                .and_then(|(_, at)| uint(at, 0xF1))?;
            Some((segment.checked_add(position)?, time))
        })
        .collect()
}

/// Without cues: every cluster whose first picture is a keyframe.
fn scan_clusters<R: Read + Seek>(
    source: &mut Source<R>,
    index: &Index,
    first: u64,
    video: Option<u32>,
) -> Result<Vec<(u64, i64)>, RemuxError> {
    let mut points = Vec::new();
    let mut at = first;
    for _ in 0..MAX_CLUSTERS {
        if at + 8 > index.end {
            break;
        }
        let found = element(source, at)?;
        let mut start = None;
        let next = if found.id == CLUSTER {
            // A known size lets the walk stop at the first picture and jump ahead.
            let stop_early = found.size.is_some();
            index.cluster(source, at, &mut |_, block| {
                if video.is_some_and(|video| video != block.track) {
                    return Ok(true);
                }
                start.get_or_insert((block.key, block.time));
                Ok(!stop_early)
            })?
        } else {
            found
                .size
                .and_then(|size| found.data.checked_add(size))
                .ok_or(DAMAGED)?
        };
        if let Some((true, time)) = start {
            points.push((at, time));
        }
        if next <= at {
            break;
        }
        at = next;
    }
    Ok(points)
}
