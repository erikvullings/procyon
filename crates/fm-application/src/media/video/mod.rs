//! Video playback beyond the web view's codecs (task 0519): what a file holds, its subtitles,
//! and fragmented MP4 made on the fly without re-encoding the pictures.

mod ffmpeg;
mod subtitles;
#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex, PoisonError};

use fm_archive::RangeReader;
use fm_domain::{EntryId, Location};
use fm_metadata::{
    AacStream, Codec, ReadLimits, RemuxError, Remuxer, Track, TrackKind, subtitle_to_webvtt,
};
use fm_transport_dto::{
    DescribeVideoRequestDto, ReadVideoSubtitleRequestDto, VideoCodecDto, VideoDescriptionDto,
    VideoSubtitleDocumentDto, VideoSubtitleDto, VideoTrackDto, VideoTrackKindDto,
};
use fm_vfs::{EntryRef, ProviderRegistry};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

use crate::error::ApplicationError;
use crate::media::thumbnails::sources::refuse_online_only;

/// Opened files kept, so that each fragment does not read the index again.
const CACHED_FILES: usize = 4;
/// Parsers running at once.
const PARALLEL_PARSES: usize = 4;
/// Most audio frames of the fragment before handed to the encoder.
const MAX_PREROLL: usize = 64;

/// One part of the repackaged stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoSegmentRequest {
    /// The video track, when pictures are wanted.
    pub video: Option<u32>,
    /// The audio track, when sound is wanted.
    pub audio: Option<u32>,
    /// Convert the audio to AAC with the system `ffmpeg`.
    pub transcode: bool,
    /// The fragment number; `None` for the initialization segment.
    pub part: Option<usize>,
}

type Opened = Arc<Mutex<Remuxer<RangeReader>>>;
type Key = (Location, u64);

/// Describes, repackages and subtitles videos for the player.
pub(crate) struct VideoService {
    opened: Mutex<Vec<(Key, Opened)>>,
    parses: Semaphore,
}

impl Default for VideoService {
    fn default() -> Self {
        Self {
            opened: Mutex::new(Vec::new()),
            parses: Semaphore::new(PARALLEL_PARSES),
        }
    }
}

fn cloud_only() -> ApplicationError {
    ApplicationError::InvalidRequest("the file is only in the cloud".to_owned())
}

fn remux_error(error: RemuxError) -> ApplicationError {
    ApplicationError::InvalidRequest(error.to_string())
}

fn codec_dto(codec: &Codec) -> VideoCodecDto {
    match codec {
        Codec::H264 => VideoCodecDto::H264,
        Codec::Hevc => VideoCodecDto::Hevc,
        Codec::Vp9 => VideoCodecDto::Vp9,
        Codec::Av1 => VideoCodecDto::Av1,
        Codec::Aac => VideoCodecDto::Aac,
        Codec::Opus => VideoCodecDto::Opus,
        Codec::Ac3 => VideoCodecDto::Ac3,
        Codec::Eac3 => VideoCodecDto::Eac3,
        Codec::Mp3 => VideoCodecDto::Mp3,
        Codec::Flac => VideoCodecDto::Flac,
        _ => VideoCodecDto::Other,
    }
}

/// The `ffmpeg` demuxer for audio that may be converted.
fn transcode_format(codec: &Codec) -> Option<&'static str> {
    match codec {
        Codec::Ac3 => Some("ac3"),
        Codec::Eac3 => Some("eac3"),
        Codec::Dts => Some("dts"),
        // Chromium plays MP3 by itself but not inside MP4.
        Codec::Mp3 => Some("mp3"),
        _ => None,
    }
}

fn track_dto(track: &Track, ffmpeg: bool) -> VideoTrackDto {
    VideoTrackDto {
        id: track.id,
        kind: match track.kind {
            TrackKind::Video => VideoTrackKindDto::Video,
            TrackKind::Audio => VideoTrackKindDto::Audio,
            TrackKind::Subtitle => VideoTrackKindDto::Subtitle,
        },
        codec: codec_dto(&track.codec),
        codec_name: track.codec.label().to_owned(),
        codec_string: track.codec_string.clone(),
        language: track.language.clone(),
        name: track.name.clone(),
        default: track.default,
        transcodable: ffmpeg && transcode_format(&track.codec).is_some(),
    }
}

impl VideoService {
    /// Runs `work` on the opened file, off the async workers.
    async fn with_file<T: Send + 'static>(
        &self,
        providers: &ProviderRegistry,
        location: &Location,
        work: impl FnOnce(&mut Remuxer<RangeReader>) -> Result<T, RemuxError> + Send + 'static,
    ) -> Result<Option<Result<T, RemuxError>>, ApplicationError> {
        refuse_online_only(providers, location)
            .await
            .map_err(|_| cloud_only())?;
        let provider = providers
            .resolve(location)
            .map_err(ApplicationError::from)?;
        let entry = EntryRef {
            id: EntryId::new(),
            location: location.clone(),
        };
        let size = provider
            .file_size(&entry, CancellationToken::new())
            .await
            .map_err(ApplicationError::from)?;
        let key = (location.clone(), size);
        let _permit = self.parses.acquire().await.map_err(|_| cloud_only())?;
        let cached = {
            let opened = self.opened.lock().unwrap_or_else(PoisonError::into_inner);
            opened
                .iter()
                .find(|(cached, _)| *cached == key)
                .map(|(_, file)| Arc::clone(file))
        };
        let file = match cached {
            Some(file) => file,
            None => {
                let Ok(reader) = RangeReader::new(provider, entry, size, CancellationToken::new())
                else {
                    // Without random access there is nothing to repackage.
                    return Ok(None);
                };
                let remuxer = tokio::task::spawn_blocking(move || {
                    Remuxer::open(reader, size, ReadLimits::default())
                })
                .await
                // A parser that panicked on a hostile file has nothing to offer.
                .map_err(|_| remux_error(RemuxError::UnsupportedContainer))?;
                let remuxer = match remuxer {
                    Ok(remuxer) => remuxer,
                    Err(RemuxError::UnsupportedContainer) => return Ok(None),
                    Err(error) => return Err(remux_error(error)),
                };
                let file = Arc::new(Mutex::new(remuxer));
                let mut opened = self.opened.lock().unwrap_or_else(PoisonError::into_inner);
                opened.truncate(CACHED_FILES - 1);
                opened.insert(0, (key, Arc::clone(&file)));
                file
            }
        };
        let result = tokio::task::spawn_blocking(move || {
            // A lock poisoned by a panic keeps a usable index: nothing is half written.
            work(&mut file.lock().unwrap_or_else(PoisonError::into_inner))
        })
        .await
        .map_err(|_| remux_error(RemuxError::UnsupportedContainer))?;
        Ok(Some(result))
    }

    pub(crate) async fn describe(
        &self,
        providers: &ProviderRegistry,
        request: DescribeVideoRequestDto,
        use_ffmpeg: bool,
    ) -> Result<VideoDescriptionDto, ApplicationError> {
        let location = Location::from(request.location);
        let ffmpeg = use_ffmpeg && ffmpeg::find().is_some();
        let read = self
            .with_file(providers, &location, move |file| {
                let tracks: Vec<VideoTrackDto> = file
                    .tracks()
                    .iter()
                    .map(|track| track_dto(track, ffmpeg))
                    .collect();
                Ok((file.duration_seconds(), file.fragment_starts(), tracks))
            })
            .await?
            .transpose()
            .map_err(remux_error)?;
        let remuxable = read.is_some();
        let (duration_seconds, fragment_starts, tracks) = read.unwrap_or_default();
        let mut subtitles: Vec<VideoSubtitleDto> = tracks
            .iter()
            .filter(|track| track.kind == VideoTrackKindDto::Subtitle)
            // Picture subtitles cannot become text.
            .filter(|track| track.codec == VideoCodecDto::Other)
            .filter(|track| matches!(track.codec_name.as_str(), "SRT" | "ASS" | "WebVTT"))
            .map(|track| VideoSubtitleDto {
                label: track
                    .name
                    .clone()
                    .or_else(|| track.language.clone())
                    .unwrap_or_else(|| format!("{} {}", track.codec_name, track.id)),
                language: track.language.clone(),
                track_id: Some(track.id),
                sidecar: None,
            })
            .collect();
        // A folder that cannot be listed only costs the sidecars.
        if let Ok(sidecars) = subtitles::find(providers, &location).await {
            subtitles.extend(sidecars.into_iter().map(|(dto, _)| dto));
        }
        Ok(VideoDescriptionDto {
            remuxable,
            duration_seconds,
            fragment_starts,
            tracks,
            subtitles,
        })
    }

    pub(crate) async fn subtitle(
        &self,
        providers: &ProviderRegistry,
        request: ReadVideoSubtitleRequestDto,
    ) -> Result<VideoSubtitleDocumentDto, ApplicationError> {
        let location = Location::from(request.location);
        let vtt = match (request.track_id, request.sidecar) {
            (Some(id), None) => {
                let cues = self
                    .with_file(providers, &location, move |file| file.subtitle_cues(id))
                    .await?
                    .ok_or(ApplicationError::NotFound)?
                    .map_err(remux_error)?;
                // Cues rendered through the same writer as sidecar files.
                subtitle_to_webvtt(fm_metadata::SubtitleFormat::Vtt, &cue_text(&cues))
            }
            (None, Some(sidecar)) => {
                subtitles::read(providers, &location, &Location::from(sidecar)).await?
            }
            _ => {
                return Err(ApplicationError::InvalidRequest(
                    "name either a track or a subtitle file".to_owned(),
                ));
            }
        };
        Ok(VideoSubtitleDocumentDto { vtt })
    }

    /// The bytes of one part of the repackaged stream.
    pub(crate) async fn segment(
        &self,
        providers: &ProviderRegistry,
        location: Location,
        request: VideoSegmentRequest,
        use_ffmpeg: bool,
    ) -> Result<Vec<u8>, ApplicationError> {
        let ids: Vec<u32> = [request.video, request.audio]
            .into_iter()
            .flatten()
            .collect();
        if ids.is_empty() {
            return Err(remux_error(RemuxError::NotAvailable));
        }
        if let (true, Some(audio)) = (request.transcode, request.audio) {
            if !use_ffmpeg {
                return Err(ApplicationError::PermissionDenied);
            }
            return self
                .transcoded(providers, &location, request.video, audio, request.part)
                .await;
        }
        self.with_file(providers, &location, move |file| match request.part {
            Some(number) => file.fragment(number, &ids),
            None => file.init_segment(&ids),
        })
        .await?
        .ok_or(ApplicationError::NotFound)?
        .map_err(remux_error)
    }

    async fn transcoded(
        &self,
        providers: &ProviderRegistry,
        location: &Location,
        video: Option<u32>,
        audio: u32,
        part: Option<usize>,
    ) -> Result<Vec<u8>, ApplicationError> {
        let video: Vec<u32> = video.into_iter().collect();
        let track = self
            .with_file(providers, location, move |file| {
                file.tracks()
                    .iter()
                    .find(|track| track.id == audio && track.kind == TrackKind::Audio)
                    .map(|track| (track.codec.clone(), track.sample_rate()))
                    .ok_or(RemuxError::NotAvailable)
            })
            .await?
            .ok_or(ApplicationError::NotFound)?
            .map_err(remux_error)?;
        let (codec, rate) = track;
        let format =
            transcode_format(&codec).ok_or_else(|| remux_error(RemuxError::NotAvailable))?;
        let sample_rate = if matches!(rate, 32_000 | 44_100) {
            rate
        } else {
            48_000
        };
        let aac = AacStream {
            sample_rate,
            channels: 2,
        };
        let Some(number) = part else {
            return self
                .with_file(providers, location, move |file| {
                    file.init_segment_with_aac(&video, &aac)
                })
                .await?
                .ok_or(ApplicationError::NotFound)?
                .map_err(remux_error);
        };
        let source = self
            .with_file(providers, location, move |file| {
                // Enough frames before this fragment to fill whole AAC frames, which hides the
                // encoder's start-up.
                let probe = file.audio_frames(number, audio, 0)?;
                let preroll = preroll_frames(probe.samples_per_frame);
                file.audio_frames(number, audio, preroll)
            })
            .await?
            .ok_or(ApplicationError::NotFound)?
            .map_err(remux_error)?;
        let program = ffmpeg::find()
            .ok_or_else(|| ApplicationError::InvalidRequest("ffmpeg was not found".to_owned()))?;
        let own = source.frames.len() - source.preroll;
        let per_frame = u64::from(source.samples_per_frame.max(1));
        let frames =
            ffmpeg::transcode_to_aac(&program, format, sample_rate, source.frames.concat()).await?;
        let frames = aligned(
            frames,
            source.preroll as u64 * per_frame,
            own as u64 * per_frame,
        );
        let start = source.start;
        self.with_file(providers, location, move |file| {
            file.fragment_with_aac(number, &video, &aac, start, frames)
        })
        .await?
        .ok_or(ApplicationError::NotFound)?
        .map_err(remux_error)
    }
}

/// The fewest source frames that make a whole number of 1024-sample AAC frames.
fn preroll_frames(samples_per_frame: u32) -> usize {
    (1..=MAX_PREROLL)
        .find(|count| (*count as u64 * u64::from(samples_per_frame)).is_multiple_of(1024))
        .unwrap_or(2)
}

/// The encoder's frames that play the fragment itself: after the preroll and the one frame of
/// priming the encoder adds in front.
fn aligned(frames: Vec<Vec<u8>>, preroll_samples: u64, own_samples: u64) -> Vec<Vec<u8>> {
    let skip = preroll_samples / 1024 + 1;
    let count = (own_samples + 512) / 1024;
    frames
        .into_iter()
        .skip(usize::try_from(skip).unwrap_or(usize::MAX))
        .take(usize::try_from(count).unwrap_or(usize::MAX))
        .collect()
}

/// `cues` written as WebVTT blocks.
fn cue_text(cues: &[fm_metadata::Cue]) -> String {
    let stamp = |millis: u64| {
        format!(
            "{:02}:{:02}:{:02}.{:03}",
            millis / 3_600_000,
            millis / 60_000 % 60,
            millis / 1000 % 60,
            millis % 1000
        )
    };
    cues.iter()
        .map(|cue| {
            // A blank line or an arrow inside the text would start another cue.
            let text = cue
                .text
                .replace("-->", "->")
                .lines()
                .filter(|line| !line.trim().is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            format!(
                "{} --> {}\n{text}\n\n",
                stamp(cue.start_ms),
                stamp(cue.end_ms)
            )
        })
        .collect()
}
