use std::io::Cursor;

use super::*;

const AAC_MKV: &[u8] = include_bytes!("fixtures/h264_aac.mkv");
const AC3_MKV: &[u8] = include_bytes!("fixtures/h264_ac3.mkv");
const MP3_AVI: &[u8] = include_bytes!("fixtures/h264_mp3.avi");
const MULTI_MP4: &[u8] = include_bytes!("fixtures/h264_multi.mp4");
const VP9_WEBM: &[u8] = include_bytes!("fixtures/vp9_opus.webm");
const XVID_AVI: &[u8] = include_bytes!("fixtures/xvid.avi");

fn open(bytes: &[u8]) -> Remuxer<Cursor<Vec<u8>>> {
    Remuxer::open(
        Cursor::new(bytes.to_vec()),
        bytes.len() as u64,
        ReadLimits::default(),
    )
    .expect("opens")
}

fn codecs(remuxer: &Remuxer<Cursor<Vec<u8>>>) -> Vec<Option<String>> {
    remuxer
        .tracks()
        .iter()
        .map(|track| track.codec_string.clone())
        .collect()
}

/// The whole stream for `ids`: what a player would append.
fn whole(remuxer: &mut Remuxer<Cursor<Vec<u8>>>, ids: &[u32]) -> Vec<u8> {
    let mut out = remuxer.init_segment(ids).expect("init");
    for number in 0..remuxer.fragment_starts().len() {
        out.extend(remuxer.fragment(number, ids).expect("fragment"));
    }
    out
}

/// Samples the `mp4` crate finds in the output, per track id.
fn sample_counts(bytes: &[u8]) -> Vec<u32> {
    let reader = mp4::Mp4Reader::read_header(Cursor::new(bytes), bytes.len() as u64)
        .expect("the output is MP4");
    let mut ids: Vec<u32> = reader.tracks().keys().copied().collect();
    ids.sort_unstable();
    ids.iter()
        .map(|id| reader.sample_count(*id).expect("count"))
        .collect()
}

#[test]
fn an_h264_aac_mkv_is_described_and_remuxed() {
    let mut remuxer = open(AAC_MKV);
    assert_eq!(remuxer.container(), Container::Matroska);
    let names = codecs(&remuxer);
    assert!(names[0].as_deref().is_some_and(|c| c.starts_with("avc1.")));
    assert_eq!(names[1].as_deref(), Some("mp4a.40.2"));
    assert_eq!(remuxer.tracks()[2].kind, TrackKind::Subtitle);
    assert!((remuxer.duration_seconds() - 6.0).abs() < 0.2);
    assert_eq!(remuxer.fragment_starts().len(), 3);
    let output = whole(&mut remuxer, &[1, 2]);
    let counts = sample_counts(&output);
    assert_eq!(counts[0], 150);
    assert!((281..=284).contains(&counts[1]), "{counts:?}");
}

#[test]
fn embedded_subtitles_become_webvtt_cues() {
    let mut remuxer = open(AAC_MKV);
    let cues = remuxer.subtitle_cues(3).expect("cues");
    assert_eq!(cues.len(), 2);
    assert_eq!((cues[0].start_ms, cues[0].end_ms), (1000, 2500));
    let mut mp4 = open(MULTI_MP4);
    let id = mp4
        .tracks()
        .iter()
        .find(|track| track.kind == TrackKind::Subtitle)
        .expect("text track")
        .id;
    let cues = mp4.subtitle_cues(id).expect("cues");
    assert_eq!(cues[1].text, "Second line");
}

#[test]
fn ac3_is_described_for_mp4() {
    let mut remuxer = open(AC3_MKV);
    assert_eq!(codecs(&remuxer)[1].as_deref(), Some("ac-3"));
    let output = whole(&mut remuxer, &[1, 2]);
    assert!(output.windows(4).any(|w| w == b"dac3"));
    let audio = remuxer.audio_frames(1, 2, 2).expect("frames");
    assert_eq!((audio.preroll, audio.samples_per_frame), (2, 1536));
    assert!((audio.start as f64 / 1e9 - 2.0).abs() < 0.1);
}

#[test]
fn an_h264_mp3_avi_is_remuxed_from_start_codes() {
    let mut remuxer = open(MP3_AVI);
    assert_eq!(remuxer.container(), Container::Avi);
    assert_eq!(codecs(&remuxer)[1].as_deref(), Some("mp4a.6B"));
    let counts = sample_counts(&whole(&mut remuxer, &[1, 2]));
    assert_eq!(counts[0], 150);
    assert!(counts[1] > 200, "{counts:?}");
}

#[test]
fn an_mp4_offers_each_audio_track() {
    let mut remuxer = open(MULTI_MP4);
    let audio: Vec<_> = remuxer
        .tracks()
        .iter()
        .filter(|track| track.kind == TrackKind::Audio)
        .map(|track| (track.id, track.language.clone()))
        .collect();
    assert_eq!(audio.len(), 2);
    assert_eq!(audio[1].1.as_deref(), Some("nld"));
    let counts = sample_counts(&whole(&mut remuxer, &[1, audio[1].0]));
    assert_eq!(counts[0], 150);
}

#[test]
fn vp9_and_opus_webm_are_described() {
    let mut remuxer = open(VP9_WEBM);
    let names = codecs(&remuxer);
    assert_eq!(names[0].as_deref(), Some("vp09.00.40.08"));
    assert_eq!(names[1].as_deref(), Some("opus"));
    assert_eq!(sample_counts(&whole(&mut remuxer, &[1, 2]))[0], 150);
}

#[test]
fn an_unsupported_codec_is_named_and_not_remuxed() {
    let mut remuxer = open(XVID_AVI);
    assert_eq!(remuxer.tracks()[0].codec.label(), "MPEG-4 Part 2");
    assert_eq!(remuxer.tracks()[0].codec_string, None);
    assert_eq!(remuxer.init_segment(&[1]), Err(RemuxError::NotAvailable));
}

#[test]
fn an_avi_with_b_frames_is_refused_rather_than_shown_out_of_order() {
    let remuxer = open(include_bytes!("fixtures/h264_bframes.avi"));
    assert_eq!(remuxer.tracks()[0].codec_string, None);
}

/// Writes the remuxed fixtures for checking with other decoders.
#[test]
#[ignore = "writes files for manual inspection"]
fn write_remuxed_fixtures() {
    let directory = std::env::var("REMUX_OUTPUT").expect("REMUX_OUTPUT");
    for (name, bytes) in [
        ("aac", AAC_MKV),
        ("ac3", AC3_MKV),
        ("avi", MP3_AVI),
        ("multi", MULTI_MP4),
        ("webm", VP9_WEBM),
    ] {
        let mut remuxer = open(bytes);
        let output = whole(&mut remuxer, &[1, 2]);
        let path = std::path::Path::new(&directory).join(format!("{name}.mp4"));
        std::fs::write(path, output).expect("write");
    }
}

#[test]
fn every_truncation_and_bit_flip_ends_without_panicking() {
    for bytes in [AAC_MKV, MP3_AVI, MULTI_MP4, VP9_WEBM] {
        for step in 0..200 {
            let at = bytes.len() * step / 200;
            let mut damaged = bytes.to_vec();
            damaged[at] ^= 0xFF;
            for case in [bytes[..at].to_vec(), damaged] {
                let length = case.len() as u64;
                let limits = ReadLimits {
                    max_reads: 20_000,
                    ..ReadLimits::default()
                };
                let Ok(mut remuxer) = Remuxer::open(Cursor::new(case), length, limits) else {
                    continue;
                };
                let ids: Vec<u32> = remuxer
                    .tracks()
                    .iter()
                    .filter(|track| track.codec_string.is_some())
                    .map(|track| track.id)
                    .collect();
                let _ = remuxer.init_segment(&ids);
                for number in 0..remuxer.fragment_starts().len().min(4) {
                    let _ = remuxer.fragment(number, &ids);
                }
                for id in 1..5 {
                    let _ = remuxer.subtitle_cues(id);
                }
            }
        }
    }
}
