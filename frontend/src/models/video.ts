import type { Location } from './location';

/** Video playback beyond the web view's codecs (task 0519), mirroring the video DTOs. */
export type VideoCodecFamily =
  | 'h264'
  | 'hevc'
  | 'vp9'
  | 'av1'
  | 'aac'
  | 'opus'
  | 'ac3'
  | 'eac3'
  | 'mp3'
  | 'flac'
  | 'other';

export interface VideoTrack {
  readonly id: number;
  readonly kind: 'video' | 'audio' | 'subtitle';
  readonly codec: VideoCodecFamily;
  readonly codecName: string;
  /** RFC 6381 string; absent when the track cannot be put into MP4. */
  readonly codecString?: string | null;
  readonly language?: string | null;
  readonly name?: string | null;
  readonly default: boolean;
  /** The system `ffmpeg` can turn this audio into AAC. */
  readonly transcodable: boolean;
}

export interface VideoSubtitle {
  readonly label: string;
  readonly language?: string | null;
  readonly trackId?: number | null;
  readonly sidecar?: Location | null;
}

export interface VideoDescription {
  readonly remuxable: boolean;
  readonly durationSeconds: number;
  readonly fragmentStarts: number[];
  readonly tracks: VideoTrack[];
  readonly subtitles: VideoSubtitle[];
}

/** One part of the repackaged stream; without `part`, the initialization segment. */
export interface VideoSegment {
  readonly video?: number;
  readonly audio?: number;
  readonly transcode: boolean;
  readonly part?: number;
}

export interface ReadVideoSubtitleRequest {
  readonly location: Location;
  readonly trackId?: number;
  readonly sidecar?: Location;
}

/** `video=1&audio=2&part=0`, understood by both hosts. */
export function videoSegmentQuery(segment: VideoSegment): URLSearchParams {
  const query = new URLSearchParams();
  if (segment.video !== undefined) query.set('video', String(segment.video));
  if (segment.audio !== undefined) query.set('audio', String(segment.audio));
  if (segment.transcode) query.set('transcode', 'true');
  if (segment.part !== undefined) query.set('part', String(segment.part));
  return query;
}
