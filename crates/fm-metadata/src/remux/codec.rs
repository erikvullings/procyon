//! Codec identification, RFC 6381 codec strings and the few bitstream headers needed to
//! describe a track in MP4.

use super::source::be;
use super::subtitle::SubtitleFormat;

/// A codec, as far as playback cares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Codec {
    /// H.264 / AVC.
    H264,
    /// H.265 / HEVC.
    Hevc,
    /// VP9.
    Vp9,
    /// AV1.
    Av1,
    /// AAC.
    Aac,
    /// Opus.
    Opus,
    /// AC-3 (Dolby Digital).
    Ac3,
    /// E-AC-3.
    Eac3,
    /// MPEG audio layer III.
    Mp3,
    /// FLAC.
    Flac,
    /// DTS.
    Dts,
    /// A text subtitle format.
    Text(SubtitleFormat),
    /// Anything else, by the container's name for it.
    Other(String),
}

impl Codec {
    /// The name shown to people.
    pub fn label(&self) -> &str {
        match self {
            Self::H264 => "H.264",
            Self::Hevc => "HEVC",
            Self::Vp9 => "VP9",
            Self::Av1 => "AV1",
            Self::Aac => "AAC",
            Self::Opus => "Opus",
            Self::Ac3 => "AC-3",
            Self::Eac3 => "E-AC-3",
            Self::Mp3 => "MP3",
            Self::Flac => "FLAC",
            Self::Dts => "DTS",
            Self::Text(SubtitleFormat::Srt) => "SRT",
            Self::Text(SubtitleFormat::Ass) => "ASS",
            Self::Text(SubtitleFormat::Vtt) => "WebVTT",
            Self::Other(name) => name,
        }
    }

    pub(super) fn text_format(&self) -> Option<SubtitleFormat> {
        match self {
            Self::Text(format) => Some(*format),
            _ => None,
        }
    }
}

/// What the muxer needs to know about a track.
#[derive(Debug, Clone, Default)]
pub(super) struct TrackConfig {
    /// `avcC`/`hvcC`/`av1C` payload, AudioSpecificConfig, `OpusHead`, FLAC metadata blocks, or
    /// the `dac3`/`dec3`/`vpcC` payload.
    pub(super) private: Vec<u8>,
    pub(super) width: u16,
    pub(super) height: u16,
    pub(super) sample_rate: u32,
    pub(super) channels: u16,
    /// Samples coded in one audio frame; 0 when it varies.
    pub(super) frame_samples: u32,
    /// H.264 stored with start codes (AVI).
    pub(super) annex_b: bool,
    /// Audio whose chunks must be cut into frames (AVI).
    pub(super) split_frames: bool,
}

/// Completes `config` from the codec private data and the first frame, and names the track for
/// `MediaSource`. `None` when it cannot be put into MP4.
pub(super) fn describe(codec: &Codec, config: &mut TrackConfig, first: &[u8]) -> Option<String> {
    let private = &config.private;
    match codec {
        Codec::H264 => {
            if private.len() < 7 || private[0] != 1 {
                return None;
            }
            Some(format!(
                "avc1.{:02x}{:02x}{:02x}",
                private[1], private[2], private[3]
            ))
        }
        Codec::Hevc => hevc_string(private),
        Codec::Av1 => {
            let (&profile, &flags) = (private.get(1)?, private.get(2)?);
            let depth = match (flags >> 6 & 1, flags >> 5 & 1) {
                (0, _) => 8,
                (_, 0) => 10,
                _ => 12,
            };
            Some(format!(
                "av01.{}.{:02}{}.{depth:02}",
                profile >> 5,
                profile & 0x1F,
                if flags >> 7 == 1 { 'H' } else { 'M' }
            ))
        }
        Codec::Vp9 => {
            // Frame marker, profile bits, and for profile 2 and 3 a depth above 8.
            let header = first.first().copied().unwrap_or(0x80);
            let profile = (header >> 5 & 1) | (header >> 4 & 1) << 1;
            let depth = if profile >= 2 { 10 } else { 8 };
            config.private = vec![1, 0, 0, 0, profile, 40, depth << 4 | 2, 1, 1, 1, 0, 0];
            Some(format!("vp09.{profile:02}.40.{depth:02}"))
        }
        Codec::Aac => {
            let (object, rate, channels) = audio_specific_config(private)?;
            if rate > 0 {
                config.sample_rate = rate;
            }
            if channels > 0 {
                config.channels = channels;
            }
            config.frame_samples = if short_frames(private) { 960 } else { 1024 };
            Some(format!("mp4a.40.{object}"))
        }
        Codec::Opus => {
            if !private.starts_with(b"OpusHead") || private.len() < 19 {
                return None;
            }
            config.channels = u16::from(private[9]);
            config.sample_rate = 48_000;
            config.frame_samples = 0;
            Some("opus".to_owned())
        }
        Codec::Flac => {
            // "fLaC", a block header, then STREAMINFO.
            let info = private.strip_prefix(b"fLaC")?.get(4..38)?;
            let block = u32::try_from(be(&info[..2])).ok()?;
            config.frame_samples = if be(&info[2..4]) == u64::from(block) {
                block
            } else {
                0
            };
            config.sample_rate = u32::try_from(be(&info[10..13]) >> 4).ok()?;
            config.private = private[4..].to_vec();
            (config.sample_rate > 0).then(|| "flac".to_owned())
        }
        Codec::Mp3 => {
            let header = mp3_header(first)?;
            config.sample_rate = header.sample_rate;
            config.channels = header.channels;
            config.frame_samples = header.samples;
            Some("mp4a.6B".to_owned())
        }
        Codec::Ac3 => {
            let header = ac3_header(first)?;
            config.sample_rate = header.sample_rate;
            config.channels = header.channels;
            config.frame_samples = 1536;
            config.private = header.config;
            Some("ac-3".to_owned())
        }
        Codec::Eac3 => {
            let header = eac3_header(first)?;
            config.sample_rate = header.sample_rate;
            config.channels = header.channels;
            config.frame_samples = header.samples;
            config.private = header.config;
            Some("ec-3".to_owned())
        }
        Codec::Dts => {
            config.frame_samples = dts_samples(first).unwrap_or(512);
            None
        }
        Codec::Text(_) | Codec::Other(_) => None,
    }
}

fn hevc_string(private: &[u8]) -> Option<String> {
    let header = private.get(..13)?;
    if header[0] != 1 {
        return None;
    }
    let space = ["", "A", "B", "C"][usize::from(header[1] >> 6)];
    let tier = if header[1] & 0x20 == 0 { 'L' } else { 'H' };
    let compatibility = u32::try_from(be(&header[2..6])).ok()?.reverse_bits();
    let mut text = format!(
        "hvc1.{space}{}.{compatibility:X}.{tier}{}",
        header[1] & 0x1F,
        header[12]
    );
    let constraints = &header[6..12];
    let used = constraints.iter().rposition(|byte| *byte != 0);
    for byte in &constraints[..used.map_or(0, |last| last + 1)] {
        text.push_str(&format!(".{byte:X}"));
    }
    Some(text)
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn take(&mut self, count: usize) -> Option<u32> {
        let mut value = 0;
        for _ in 0..count {
            let byte = self.data.get(self.at / 8)?;
            value = value << 1 | u32::from(byte >> (7 - self.at % 8) & 1);
            self.at += 1;
        }
        Some(value)
    }
}

const AAC_RATES: [u32; 13] = [
    96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000,
    7_350,
];

/// Object type, sample rate and channels of an AudioSpecificConfig.
fn audio_specific_config(data: &[u8]) -> Option<(u32, u32, u16)> {
    let mut bits = Bits { data, at: 0 };
    let mut object = bits.take(5)?;
    if object == 31 {
        object = 32 + bits.take(6)?;
    }
    let index = bits.take(4)?;
    let rate = if index == 15 {
        bits.take(24)?
    } else {
        AAC_RATES.get(index as usize).copied().unwrap_or(0)
    };
    let channels = bits.take(4)?;
    let channels = u16::try_from(if channels == 7 { 8 } else { channels }).ok()?;
    Some((object, rate, channels))
}

/// The frameLengthFlag of a plain AAC-LC configuration.
fn short_frames(data: &[u8]) -> bool {
    let mut bits = Bits { data, at: 0 };
    let plain = bits.take(5) == Some(2) && bits.take(4).is_some_and(|index| index != 15);
    plain && bits.take(4).is_some() && bits.take(1) == Some(1)
}

/// The two-byte AAC-LC AudioSpecificConfig.
pub(super) fn aac_config(rate: u32, channels: u16) -> [u8; 2] {
    let index = AAC_RATES
        .iter()
        .position(|known| *known == rate)
        .unwrap_or(3);
    let value = 2_u16 << 11 | (index as u16) << 7 | (channels & 0xF) << 3;
    value.to_be_bytes()
}

struct AudioHeader {
    sample_rate: u32,
    channels: u16,
    samples: u32,
    length: usize,
    config: Vec<u8>,
}

fn mp3_header(data: &[u8]) -> Option<AudioHeader> {
    let header = data.get(..4)?;
    if header[0] != 0xFF || header[1] & 0xE0 != 0xE0 || header[1] >> 1 & 3 != 1 {
        return None;
    }
    let version = header[1] >> 3 & 3; // 3 = MPEG 1, 2 = MPEG 2, 0 = MPEG 2.5
    let rate = [44_100, 48_000, 32_000]
        .get(usize::from(header[2] >> 2 & 3))
        .map(|rate| match version {
            3 => *rate,
            2 => rate / 2,
            _ => rate / 4,
        })?;
    let kbps: [u32; 16] = if version == 3 {
        [
            0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0,
        ]
    } else {
        [
            0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0,
        ]
    };
    let bitrate = kbps[usize::from(header[2] >> 4)] * 1000;
    let samples = if version == 3 { 1152 } else { 576 };
    let padding = u32::from(header[2] >> 1 & 1);
    (bitrate > 0).then(|| AudioHeader {
        sample_rate: rate,
        channels: if header[3] >> 6 == 3 { 1 } else { 2 },
        samples,
        length: (samples / 8 * bitrate / rate + padding) as usize,
        config: Vec::new(),
    })
}

const AC3_RATES: [u32; 3] = [48_000, 44_100, 32_000];
const AC3_CHANNELS: [u16; 8] = [2, 1, 2, 3, 3, 4, 4, 5];

fn ac3_header(data: &[u8]) -> Option<AudioHeader> {
    let header = data.get(..8)?;
    if header[..2] != [0x0B, 0x77] {
        return None;
    }
    let mut bits = Bits {
        data: header,
        at: 32,
    };
    let fscod = bits.take(2)?;
    let frmsizecod = bits.take(6)?;
    let bsid = bits.take(5)?;
    let bsmod = bits.take(3)?;
    let acmod = bits.take(3)?;
    if fscod == 3 || frmsizecod > 37 || bsid > 10 {
        return None;
    }
    // Mix levels precede the low-frequency flag depending on the channel mode.
    if acmod & 1 != 0 && acmod != 1 {
        bits.take(2)?;
    }
    if acmod & 4 != 0 {
        bits.take(2)?;
    }
    if acmod == 2 {
        bits.take(2)?;
    }
    let lfe = bits.take(1)?;
    let kbps: [u32; 19] = [
        32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 448, 512, 576, 640,
    ];
    let bitrate = kbps[(frmsizecod / 2) as usize];
    let words = match fscod {
        0 => bitrate * 2,
        1 => bitrate * 96_000 / 44_100 + (frmsizecod & 1),
        _ => bitrate * 3,
    };
    let config =
        fscod << 22 | bsid << 17 | bsmod << 14 | acmod << 11 | lfe << 10 | (frmsizecod / 2) << 5;
    Some(AudioHeader {
        sample_rate: AC3_RATES[fscod as usize],
        channels: AC3_CHANNELS[acmod as usize] + lfe as u16,
        samples: 1536,
        length: words as usize * 2,
        config: config.to_be_bytes()[1..].to_vec(),
    })
}

fn eac3_header(data: &[u8]) -> Option<AudioHeader> {
    let header = data.get(..6)?;
    if header[..2] != [0x0B, 0x77] {
        return None;
    }
    let mut bits = Bits {
        data: header,
        at: 16,
    };
    bits.take(5)?; // stream type and substream id
    let length = (bits.take(11)? as usize + 1) * 2;
    let fscod = bits.take(2)?;
    let (rate, blocks, rate_code) = if fscod == 3 {
        let code = bits.take(2)?;
        (*AC3_RATES.get(code as usize)? / 2, 6, code)
    } else {
        let code = bits.take(2)?;
        (
            AC3_RATES[fscod as usize],
            [1, 2, 3, 6][code as usize],
            fscod,
        )
    };
    let acmod = bits.take(3)?;
    let lfe = bits.take(1)?;
    let bsid = bits.take(5)?;
    if !(11..=16).contains(&bsid) {
        return None;
    }
    let samples: u32 = blocks * 256;
    let data_rate = (length as u32 * 8).saturating_mul(rate) / samples / 1000;
    // dec3: data rate, one independent substream without dependents.
    let value = (u64::from(data_rate.min(0x1FFF)) << 3) << 24
        | u64::from(rate_code) << 22
        | u64::from(bsid) << 17
        | u64::from(acmod) << 9
        | u64::from(lfe) << 8;
    Some(AudioHeader {
        sample_rate: rate,
        channels: AC3_CHANNELS[acmod as usize] + lfe as u16,
        samples,
        length,
        config: value.to_be_bytes()[3..].to_vec(),
    })
}

fn dts_samples(data: &[u8]) -> Option<u32> {
    let header = data.get(..8)?;
    if header[..4] != [0x7F, 0xFE, 0x80, 0x01] {
        return None;
    }
    let mut bits = Bits {
        data: header,
        at: 38,
    };
    Some((bits.take(7)? + 1) * 32)
}

/// Samples in an Opus packet, at 48 kHz, from its table-of-contents byte.
pub(super) fn opus_samples(packet: &[u8]) -> u32 {
    let Some(&toc) = packet.first() else {
        return 960;
    };
    let config = toc >> 3;
    let frame = match config {
        0..=11 => [480, 960, 1920, 2880][usize::from(config % 4)],
        12..=15 => [480, 960][usize::from(config % 2)],
        _ => [120, 240, 480, 960][usize::from(config % 4)],
    };
    let count = match toc & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => u32::from(packet.get(1).copied().unwrap_or(1) & 0x3F),
    };
    (frame * count).min(5760)
}

/// Cuts an elementary MP3, AC-3 or E-AC-3 stream into frames; other bytes are skipped.
pub(super) fn split_frames(codec: &Codec, data: &[u8]) -> Vec<Vec<u8>> {
    let parse = match codec {
        Codec::Mp3 => mp3_header,
        Codec::Ac3 => ac3_header,
        Codec::Eac3 => eac3_header,
        _ => return vec![data.to_vec()],
    };
    let mut frames = Vec::new();
    let mut at = 0;
    while at < data.len() {
        match parse(&data[at..]) {
            Some(header) if header.length > 4 && at + header.length <= data.len() => {
                frames.push(data[at..at + header.length].to_vec());
                at += header.length;
            }
            _ => at += 1,
        }
    }
    frames
}

/// The NAL units of an Annex B stream (start codes removed).
pub(super) fn nal_units(data: &[u8]) -> Vec<&[u8]> {
    let mut units = Vec::new();
    let mut start = None;
    let mut at = 0;
    while at + 3 <= data.len() {
        if data[at..at + 3] == [0, 0, 1] {
            if let Some(from) = start {
                let mut end = at;
                while end > from && data[end - 1] == 0 {
                    end -= 1;
                }
                units.push(&data[from..end]);
            }
            at += 3;
            start = Some(at);
        } else {
            at += 1;
        }
    }
    if let Some(from) = start {
        units.push(&data[from..]);
    }
    units.retain(|unit| !unit.is_empty());
    units
}

/// Replaces start codes with four-byte lengths, as MP4 stores H.264.
pub(super) fn annex_b_to_length_prefixed(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 16);
    for unit in nal_units(data) {
        out.extend_from_slice(&(unit.len() as u32).to_be_bytes());
        out.extend_from_slice(unit);
    }
    out
}

/// An `avcC` payload from the parameter sets found in an Annex B stream.
pub(super) fn avc_config(data: &[u8]) -> Option<Vec<u8>> {
    let units = nal_units(data);
    let sps = units.iter().find(|unit| unit[0] & 0x1F == 7)?;
    let pps = units.iter().find(|unit| unit[0] & 0x1F == 8)?;
    let (sps_length, pps_length) = (
        u16::try_from(sps.len()).ok()?,
        u16::try_from(pps.len()).ok()?,
    );
    let mut config = vec![1, *sps.get(1)?, *sps.get(2)?, *sps.get(3)?, 0xFF, 0xE1];
    config.extend_from_slice(&sps_length.to_be_bytes());
    config.extend_from_slice(sps);
    config.push(1);
    config.extend_from_slice(&pps_length.to_be_bytes());
    config.extend_from_slice(pps);
    Some(config)
}

/// Whether any slice in the Annex B `frame` is bidirectionally predicted, so frames are shown
/// in another order than they are stored.
pub(super) fn has_b_slice(frame: &[u8]) -> bool {
    nal_units(frame)
        .iter()
        .filter(|unit| matches!(unit[0] & 0x1F, 1 | 5))
        .any(|unit| {
            let mut bits = Bits {
                data: &unit[1..unit.len().min(16)],
                at: 0,
            };
            // first_mb_in_slice, then slice_type.
            exp_golomb(&mut bits).is_some()
                && exp_golomb(&mut bits).is_some_and(|kind| kind % 5 == 1)
        })
}

fn exp_golomb(bits: &mut Bits<'_>) -> Option<u32> {
    let mut zeros = 0;
    while bits.take(1)? == 0 {
        zeros += 1;
        if zeros > 31 {
            return None;
        }
    }
    Some((1 << zeros) - 1 + bits.take(zeros)?)
}
