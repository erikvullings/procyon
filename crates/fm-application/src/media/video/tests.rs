use std::path::Path;
use std::sync::Arc;

use fm_domain::Location;
use fm_vfs::ProviderRegistry;
use fm_vfs_local::LocalFileSystemProvider;

use super::*;

const AAC_MKV: &[u8] = include_bytes!("../../../../fm-metadata/src/remux/fixtures/h264_aac.mkv");
const MP3_AVI: &[u8] = include_bytes!("../../../../fm-metadata/src/remux/fixtures/h264_mp3.avi");
const AC3_MKV: &[u8] = include_bytes!("../../../../fm-metadata/src/remux/fixtures/h264_ac3.mkv");

fn providers() -> ProviderRegistry {
    let mut providers = ProviderRegistry::new();
    providers.register(Arc::new(LocalFileSystemProvider));
    providers
}

fn write(folder: &Path, name: &str, bytes: &[u8]) -> Location {
    let path = folder.join(name);
    std::fs::write(&path, bytes).expect("write");
    Location::from_native_path(&path).expect("location")
}

fn describe_request(location: &Location) -> DescribeVideoRequestDto {
    DescribeVideoRequestDto {
        location: location.clone().into(),
    }
}

fn part(part: Option<usize>, transcode: bool) -> VideoSegmentRequest {
    VideoSegmentRequest {
        video: Some(1),
        audio: Some(2),
        transcode,
        part,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_video_lists_its_tracks_sidecar_and_embedded_subtitles() {
    let folder = tempfile::tempdir().expect("temp dir");
    let video = write(folder.path(), "film.mkv", AAC_MKV);
    write(
        folder.path(),
        "film.nl.srt",
        b"1\r\n00:00:01,000 --> 00:00:02,000\r\nHallo <script>\r\n",
    );
    let service = VideoService::default();
    let providers = providers();

    let description = service
        .describe(&providers, describe_request(&video), false)
        .await
        .expect("described");

    assert!(description.remuxable);
    assert_eq!(description.fragment_starts.len(), 3);
    assert_eq!(description.tracks[0].codec, VideoCodecDto::H264);
    let labels: Vec<_> = description
        .subtitles
        .iter()
        .map(|subtitle| subtitle.label.as_str())
        .collect();
    assert_eq!(labels, ["eng", "nl (SRT)"]);

    let sidecar = service
        .subtitle(
            &providers,
            ReadVideoSubtitleRequestDto {
                location: video.clone().into(),
                track_id: None,
                sidecar: description.subtitles[1].sidecar.clone(),
            },
        )
        .await
        .expect("sidecar");
    assert!(sidecar.vtt.starts_with("WEBVTT"));
    assert!(sidecar.vtt.contains("Hallo &lt;script&gt;"));

    let embedded = service
        .subtitle(
            &providers,
            ReadVideoSubtitleRequestDto {
                location: video.into(),
                track_id: description.subtitles[0].track_id,
                sidecar: None,
            },
        )
        .await
        .expect("embedded");
    assert!(embedded.vtt.contains("00:00:01.000 --> 00:00:02.500"));
    assert!(embedded.vtt.contains("Hello <i>there</i>"));
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_subtitle_beside_the_video_is_read() {
    let folder = tempfile::tempdir().expect("temp dir");
    let video = write(folder.path(), "film.mkv", AAC_MKV);
    let secret = write(
        folder.path(),
        "secret.srt",
        b"1\n00:00:01,000 --> 00:00:02,000\nx\n",
    );

    let result = VideoService::default()
        .subtitle(
            &providers(),
            ReadVideoSubtitleRequestDto {
                location: video.into(),
                track_id: None,
                sidecar: Some(secret.into()),
            },
        )
        .await;

    assert!(matches!(result, Err(ApplicationError::NotFound)));
}

#[tokio::test(flavor = "multi_thread")]
async fn segments_are_an_initialization_segment_and_fragments() {
    let folder = tempfile::tempdir().expect("temp dir");
    let video = write(folder.path(), "film.mkv", AAC_MKV);
    let service = VideoService::default();
    let providers = providers();

    let init = service
        .segment(&providers, video.clone(), part(None, false), false)
        .await
        .expect("init");
    assert_eq!(&init[4..8], b"ftyp");
    let fragment = service
        .segment(&providers, video.clone(), part(Some(1), false), false)
        .await
        .expect("fragment");
    assert_eq!(&fragment[4..8], b"moof");

    for request in [part(Some(3), false), part(None, true)] {
        assert!(
            service
                .segment(&providers, video.clone(), request, false)
                .await
                .is_err()
        );
    }
}

/// Runs only where `ffmpeg` is installed.
#[tokio::test(flavor = "multi_thread")]
async fn ac3_is_converted_to_aac_when_ffmpeg_is_allowed() {
    if ffmpeg::find().is_none() {
        return;
    }
    let folder = tempfile::tempdir().expect("temp dir");
    let video = write(folder.path(), "film.mkv", AC3_MKV);
    let service = VideoService::default();
    let providers = providers();

    let description = service
        .describe(&providers, describe_request(&video), true)
        .await
        .expect("described");
    assert!(description.tracks[1].transcodable);
    let init = service
        .segment(&providers, video.clone(), part(None, true), true)
        .await
        .expect("init");
    assert!(init.windows(4).any(|window| window == b"mp4a"));
    let mut frames = 0;
    for number in 0..3 {
        let fragment = service
            .segment(&providers, video.clone(), part(Some(number), true), true)
            .await
            .expect("fragment");
        // The second run of each fragment is the audio: its sample count.
        let at = fragment
            .windows(4)
            .enumerate()
            .filter(|(_, window)| *window == b"trun")
            .nth(1)
            .expect("audio run")
            .0;
        frames += u32::from_be_bytes(fragment[at + 8..at + 12].try_into().expect("count"));
    }
    // Six seconds at 48 kHz in frames of 1024 samples.
    assert!((278..=285).contains(&frames), "{frames}");
}

/// Runs only where `ffmpeg` is installed.
#[tokio::test(flavor = "multi_thread")]
async fn mp3_in_avi_is_converted_to_aac() {
    if ffmpeg::find().is_none() {
        return;
    }
    let folder = tempfile::tempdir().expect("temp dir");
    let video = write(folder.path(), "film.avi", MP3_AVI);
    let fragment = VideoService::default()
        .segment(&providers(), video, part(Some(1), true), true)
        .await
        .expect("fragment");
    assert_eq!(&fragment[4..8], b"moof");
}

#[test]
fn the_preroll_fills_whole_encoder_frames() {
    assert_eq!(preroll_frames(1536), 2);
    assert_eq!(preroll_frames(512), 2);
    assert_eq!(preroll_frames(1152), 8);
    let frames: Vec<Vec<u8>> = (0..10).map(|frame| vec![frame]).collect();
    // Two AC-3 frames of preroll are three encoder frames, after one of priming.
    assert_eq!(aligned(frames, 3072, 2048), vec![vec![4], vec![5]]);
}
