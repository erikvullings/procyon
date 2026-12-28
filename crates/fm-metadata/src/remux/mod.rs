//! Repackaging MKV/WebM, AVI and MOV/MP4 streams as fragmented MP4 without re-encoding (task
//! 0519). Every input is untrusted: sizes are checked before anything is allocated and each
//! request reads within a [`ReadLimits`] budget.

mod avi;
mod codec;
mod fmp4;
mod mkv;
mod mp4_source;
mod source;
mod subtitle;
mod table;
#[cfg(test)]
mod tests;

use std::io::{Read, Seek};

use thiserror::Error;

pub use codec::Codec;
pub use source::ReadLimits;
pub use subtitle::{SubtitleFormat, subtitle_to_webvtt};

use codec::TrackConfig;
use source::Source;

/// Largest single sample (one video frame or audio packet).
const MAX_SAMPLE_BYTES: u64 = 32 * 1024 * 1024;
/// Most sample bytes in one fragment.
const MAX_FRAGMENT_BYTES: u64 = 96 * 1024 * 1024;
/// Most samples of one fragment.
const MAX_FRAGMENT_SAMPLES: usize = 100_000;
/// Most tracks reported.
const MAX_TRACKS: usize = 64;
/// Shortest fragment aimed for, in nanoseconds.
const FRAGMENT_NANOS: i64 = 2_000_000_000;

/// Why a file could not be remuxed.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum RemuxError {
    /// Not a container this module reads.
    #[error("the container is not supported")]
    UnsupportedContainer,
    /// The structure is broken.
    #[error("the file is damaged: {0}")]
    Malformed(&'static str),
    /// Something declares more than is accepted.
    #[error("the file has a structure that is too large")]
    TooLarge,
    /// The read or time budget was spent.
    #[error("reading the file took too long")]
    Budget,
    /// Reading failed.
    #[error("reading failed: {0}")]
    Io(String),
    /// A track or fragment that does not exist, or cannot be put into MP4.
    #[error("the requested track or part is not available")]
    NotAvailable,
}

/// The kind of a track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackKind {
    /// Pictures.
    Video,
    /// Sound.
    Audio,
    /// Text.
    Subtitle,
}

/// The container a file turned out to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    /// Matroska or WebM.
    Matroska,
    /// AVI.
    Avi,
    /// MP4 or QuickTime.
    Mp4,
}

/// One track of a file.
#[derive(Debug, Clone)]
pub struct Track {
    /// Stable within the file.
    pub id: u32,
    /// What it holds.
    pub kind: TrackKind,
    /// Its codec.
    pub codec: Codec,
    /// The RFC 6381 codec string, for tracks that can be put into MP4.
    pub codec_string: Option<String>,
    /// Language tag as stored (ISO 639 or BCP 47).
    pub language: Option<String>,
    /// Title of the track.
    pub name: Option<String>,
    /// Marked as the default.
    pub default: bool,
    config: TrackConfig,
}

impl Track {
    /// Samples per second of an audio track.
    pub fn sample_rate(&self) -> u32 {
        self.config.sample_rate
    }
}

/// One coded frame.
#[derive(Debug, Clone)]
struct Sample {
    /// Presentation time in nanoseconds.
    pts: i64,
    /// Decode time, when the container stores it.
    dts: Option<i64>,
    /// Duration in nanoseconds; 0 when unknown.
    duration: i64,
    key: bool,
    offset: u64,
    length: u32,
    /// Bytes the container stripped from the front of the frame.
    prefix: std::sync::Arc<[u8]>,
}

/// One subtitle line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cue {
    /// Start in milliseconds.
    pub start_ms: u64,
    /// End in milliseconds.
    pub end_ms: u64,
    /// The text, without markup of the source format.
    pub text: String,
}

enum Index {
    Matroska(mkv::Index),
    Avi(table::Index),
    Mp4(table::Index),
}

/// An opened file: its tracks and where its fragments are.
pub struct Remuxer<R> {
    source: Source<R>,
    limits: ReadLimits,
    index: Index,
    tracks: Vec<Track>,
    duration: i64,
    /// Start time of every fragment in nanoseconds.
    starts: Vec<i64>,
}

/// What a demuxer found on opening.
struct Opened {
    index: Index,
    tracks: Vec<Track>,
    duration: i64,
    starts: Vec<i64>,
}

impl<R: Read + Seek> Remuxer<R> {
    /// Reads the index of the `length`-byte file behind `reader`.
    pub fn open(reader: R, length: u64, limits: ReadLimits) -> Result<Self, RemuxError> {
        let mut source = Source::new(reader, length, limits);
        let mut magic = [0; 12];
        if length < 12 {
            return Err(RemuxError::UnsupportedContainer);
        }
        source.read_at(0, &mut magic)?;
        let opened = if magic[..4] == [0x1A, 0x45, 0xDF, 0xA3] {
            mkv::open(&mut source)?
        } else if &magic[..4] == b"RIFF" && &magic[8..] == b"AVI " {
            avi::open(&mut source)?
        } else if matches!(
            &magic[4..8],
            b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free"
        ) {
            mp4_source::open(&mut source)?
        } else {
            return Err(RemuxError::UnsupportedContainer);
        };
        Ok(Self {
            source,
            limits,
            index: opened.index,
            tracks: opened.tracks,
            duration: opened.duration,
            starts: opened.starts,
        })
    }

    /// The container.
    pub fn container(&self) -> Container {
        match self.index {
            Index::Matroska(_) => Container::Matroska,
            Index::Avi(_) => Container::Avi,
            Index::Mp4(_) => Container::Mp4,
        }
    }

    /// Every track, in file order.
    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    /// Length of the whole file in seconds; 0 when unknown.
    pub fn duration_seconds(&self) -> f64 {
        self.duration.max(0) as f64 / 1e9
    }

    /// The start time, in seconds, of every fragment.
    pub fn fragment_starts(&self) -> Vec<f64> {
        self.starts
            .iter()
            .map(|start| *start as f64 / 1e9)
            .collect()
    }

    fn selected(&self, ids: &[u32]) -> Result<Vec<Track>, RemuxError> {
        ids.iter()
            .map(|id| {
                self.tracks
                    .iter()
                    .find(|track| track.id == *id && track.codec_string.is_some())
                    .cloned()
                    .ok_or(RemuxError::NotAvailable)
            })
            .collect()
    }

    /// The initialization segment for the tracks in `ids`.
    pub fn init_segment(&mut self, ids: &[u32]) -> Result<Vec<u8>, RemuxError> {
        let tracks = self.selected(ids)?;
        Ok(fmp4::init_segment(&tracks))
    }

    fn samples(&mut self, number: usize, ids: &[u32]) -> Result<Vec<Vec<Sample>>, RemuxError> {
        if number >= self.starts.len() {
            return Err(RemuxError::NotAvailable);
        }
        let end = self.starts.get(number + 1).copied();
        match &self.index {
            Index::Matroska(index) => index.fragment(&mut self.source, number, ids),
            Index::Avi(index) | Index::Mp4(index) => {
                index.fragment(number, self.starts[number], end, ids)
            }
        }
    }

    fn payload(&mut self, sample: &Sample, track: &Track) -> Result<Vec<u8>, RemuxError> {
        let mut data = sample.prefix.to_vec();
        data.extend(self.source.bytes(
            sample.offset,
            u64::from(sample.length),
            MAX_SAMPLE_BYTES,
        )?);
        if track.config.annex_b {
            data = codec::annex_b_to_length_prefixed(&data);
        }
        Ok(data)
    }

    /// Fragment `number` (`moof` + `mdat`) with the tracks in `ids`, in the order of the
    /// initialization segment.
    pub fn fragment(&mut self, number: usize, ids: &[u32]) -> Result<Vec<u8>, RemuxError> {
        self.source.renew(self.limits);
        let tracks = self.selected(ids)?;
        let samples = self.samples(number, ids)?;
        let mut runs = Vec::with_capacity(tracks.len());
        let mut total = 0_u64;
        for (track, samples) in tracks.iter().zip(samples) {
            let mut payloads = Vec::with_capacity(samples.len());
            for sample in &samples {
                total += u64::from(sample.length);
                if total > MAX_FRAGMENT_BYTES {
                    return Err(RemuxError::TooLarge);
                }
                payloads.push(self.payload(sample, track)?);
            }
            // AVI chunks do not follow audio frame boundaries.
            if track.config.split_frames {
                runs.push(fmp4::Run::from_stream(track, &samples, &payloads.concat()));
            } else {
                runs.push(fmp4::Run::new(track, &samples, payloads));
            }
        }
        let sequence = u32::try_from(number + 1).map_err(|_| RemuxError::TooLarge)?;
        Ok(fmp4::media_segment(sequence, &runs))
    }

    /// The raw audio frames of fragment `number` preceded by the last `preroll` frames of the
    /// fragment before, for a transcoder. Returns the frames and how many of them are preroll,
    /// with the fragment's own start time in nanoseconds.
    pub fn audio_frames(
        &mut self,
        number: usize,
        id: u32,
        preroll: usize,
    ) -> Result<AudioFrames, RemuxError> {
        self.source.renew(self.limits);
        let track = self
            .tracks
            .iter()
            .find(|track| track.id == id && track.kind == TrackKind::Audio)
            .cloned()
            .ok_or(RemuxError::NotAvailable)?;
        let read = |this: &mut Self, number: usize| -> Result<(i64, Vec<Vec<u8>>), RemuxError> {
            let samples = this.samples(number, &[id])?.pop().unwrap_or_default();
            let start = samples
                .first()
                .map_or(this.starts[number], |first| first.pts);
            let mut frames = Vec::with_capacity(samples.len());
            let mut total = 0_u64;
            for sample in &samples {
                total += u64::from(sample.length);
                if total > MAX_FRAGMENT_BYTES {
                    return Err(RemuxError::TooLarge);
                }
                frames.push(this.payload(sample, &track)?);
            }
            if track.config.split_frames {
                frames = codec::split_frames(&track.codec, &frames.concat());
            }
            Ok((start, frames))
        };
        let (start, own) = read(self, number)?;
        let mut frames = Vec::new();
        if number > 0 {
            let (_, before) = read(self, number - 1)?;
            let skip = before.len().saturating_sub(preroll);
            frames.extend(before.into_iter().skip(skip));
        }
        let preroll = frames.len();
        frames.extend(own);
        Ok(AudioFrames {
            frames,
            preroll,
            start,
            sample_rate: track.config.sample_rate,
            samples_per_frame: track.config.frame_samples,
        })
    }

    /// The initialization segment and fragment pieces for transcoded AAC audio: the source
    /// video tracks `video` plus an AAC track with the given parameters.
    pub fn init_segment_with_aac(
        &mut self,
        video: &[u32],
        aac: &AacStream,
    ) -> Result<Vec<u8>, RemuxError> {
        let mut tracks = self.selected(video)?;
        tracks.push(aac.track());
        Ok(fmp4::init_segment(&tracks))
    }

    /// Like [`Self::fragment`] with the audio replaced by the transcoded frames in `aac`, whose
    /// first frame plays at `start` nanoseconds.
    pub fn fragment_with_aac(
        &mut self,
        number: usize,
        video: &[u32],
        aac: &AacStream,
        start: i64,
        frames: Vec<Vec<u8>>,
    ) -> Result<Vec<u8>, RemuxError> {
        self.source.renew(self.limits);
        let tracks = self.selected(video)?;
        let samples = self.samples(number, video)?;
        let mut runs = Vec::new();
        for (track, samples) in tracks.iter().zip(samples) {
            let payloads = samples
                .iter()
                .map(|sample| self.payload(sample, track))
                .collect::<Result<Vec<_>, _>>()?;
            runs.push(fmp4::Run::new(track, &samples, payloads));
        }
        let audio = aac.track();
        runs.push(fmp4::Run::audio(&audio, start, frames));
        let sequence = u32::try_from(number + 1).map_err(|_| RemuxError::TooLarge)?;
        Ok(fmp4::media_segment(sequence, &runs))
    }

    /// Every line of the text subtitle track `id`. Scans the whole file for Matroska.
    pub fn subtitle_cues(&mut self, id: u32) -> Result<Vec<Cue>, RemuxError> {
        self.source.renew(self.limits);
        let format = self
            .tracks
            .iter()
            .find(|track| track.id == id && track.kind == TrackKind::Subtitle)
            .and_then(|track| track.codec.text_format())
            .ok_or(RemuxError::NotAvailable)?;
        match &self.index {
            Index::Matroska(index) => index.subtitles(&mut self.source, id, format),
            Index::Mp4(index) => mp4_source::subtitles(index, &mut self.source, id),
            Index::Avi(_) => Err(RemuxError::NotAvailable),
        }
    }
}

/// Audio frames handed to a transcoder.
#[derive(Debug, Clone)]
pub struct AudioFrames {
    /// Coded frames, preroll first.
    pub frames: Vec<Vec<u8>>,
    /// Number of preroll frames.
    pub preroll: usize,
    /// Presentation time of the first frame after the preroll, in nanoseconds.
    pub start: i64,
    /// Samples per second.
    pub sample_rate: u32,
    /// Samples coded in each frame; 0 when it varies.
    pub samples_per_frame: u32,
}

/// The parameters of a transcoded AAC stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AacStream {
    /// Samples per second.
    pub sample_rate: u32,
    /// Channel count.
    pub channels: u16,
}

impl AacStream {
    fn track(&self) -> Track {
        let config = codec::aac_config(self.sample_rate, self.channels);
        Track {
            id: AAC_TRACK_ID,
            kind: TrackKind::Audio,
            codec: Codec::Aac,
            codec_string: Some("mp4a.40.2".to_owned()),
            language: None,
            name: None,
            default: true,
            config: TrackConfig {
                private: config.to_vec(),
                sample_rate: self.sample_rate,
                channels: self.channels,
                frame_samples: 1024,
                ..TrackConfig::default()
            },
        }
    }
}

/// Track id of the transcoded audio, above any the source uses.
const AAC_TRACK_ID: u32 = 1000;

/// Groups keyframe times into fragments of at least [`FRAGMENT_NANOS`].
fn fragment_starts(keyframes: impl IntoIterator<Item = i64>) -> Vec<i64> {
    let mut starts: Vec<i64> = Vec::new();
    for time in keyframes {
        if starts
            .last()
            .is_none_or(|last| time >= last.saturating_add(FRAGMENT_NANOS))
        {
            starts.push(time);
        }
    }
    starts
}
