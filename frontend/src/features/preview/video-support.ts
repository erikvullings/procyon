import type { VideoCodecFamily } from '../../models/video';

/** Which codecs this web view plays through `MediaSource` in MP4 (task 0519). */
export type VideoCodecSupport = Readonly<Record<VideoCodecFamily, boolean>>;

/** A representative type per codec family. */
const SAMPLES: Readonly<Record<Exclude<VideoCodecFamily, 'other'>, string>> = {
  h264: 'video/mp4; codecs="avc1.640028"',
  hevc: 'video/mp4; codecs="hvc1.1.6.L93.B0"',
  vp9: 'video/mp4; codecs="vp09.00.40.08"',
  av1: 'video/mp4; codecs="av01.0.08M.08"',
  aac: 'audio/mp4; codecs="mp4a.40.2"',
  opus: 'audio/mp4; codecs="opus"',
  ac3: 'audio/mp4; codecs="ac-3"',
  eac3: 'audio/mp4; codecs="ec-3"',
  mp3: 'audio/mp4; codecs="mp4a.6B"',
  flac: 'audio/mp4; codecs="flac"',
};

export type IsTypeSupported = (type: string) => boolean;

function hostIsTypeSupported(type: string): boolean {
  return typeof MediaSource === 'function' && MediaSource.isTypeSupported(type);
}

export function detectVideoCodecSupport(
  isTypeSupported: IsTypeSupported = hostIsTypeSupported,
): VideoCodecSupport {
  const support: Record<VideoCodecFamily, boolean> = {
    h264: false,
    hevc: false,
    vp9: false,
    av1: false,
    aac: false,
    opus: false,
    ac3: false,
    eac3: false,
    mp3: false,
    flac: false,
    other: false,
  };
  for (const [family, type] of Object.entries(SAMPLES)) {
    support[family as VideoCodecFamily] = isTypeSupported(type);
  }
  return support;
}

let detected: VideoCodecSupport | undefined;

/** The host's support, asked once. */
export function videoCodecSupport(): VideoCodecSupport {
  detected ??= detectVideoCodecSupport();
  return detected;
}
