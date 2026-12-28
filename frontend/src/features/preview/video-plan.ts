import type { VideoDescription, VideoTrack } from '../../models/video';
import type { VideoCodecSupport } from './video-support';

/** How a video is to be played on this host. */
export type VideoPlan =
  /** The media element reads the file itself. */
  | { readonly kind: 'direct' }
  /** The backend repackages it as fragmented MP4. */
  | {
      readonly kind: 'remux';
      readonly video?: number;
      readonly audio?: number;
      /** The backend converts the audio to AAC with `ffmpeg`. */
      readonly transcode: boolean;
      readonly mimeType: string;
    }
  /** It cannot be played here; `codecs` names what is missing, when known. */
  | { readonly kind: 'external'; readonly codecs: readonly string[] };

/** Containers a media element usually opens without help. */
const DIRECT = new Set(['mp4', 'm4v', 'mov', 'webm', 'ogv']);
const AAC = 'mp4a.40.2';

/** The audio track the file would play by itself. */
export function defaultAudio(description: VideoDescription): VideoTrack | undefined {
  const audio = description.tracks.filter((track) => track.kind === 'audio');
  return audio.find((track) => track.default) ?? audio[0];
}

export interface VideoPlanRequest {
  readonly extension: string;
  readonly description: VideoDescription | undefined;
  readonly support: VideoCodecSupport;
  /** The person's choice in a file with several audio tracks. */
  readonly audioTrack?: number;
  /** The media element refused the file itself. */
  readonly directFailed?: boolean;
}

export function planVideo({
  extension,
  description,
  support,
  audioTrack,
  directFailed = false,
}: VideoPlanRequest): VideoPlan {
  const container = extension.toLowerCase();
  const chosen = description?.tracks.find(
    (track) => track.kind === 'audio' && track.id === audioTrack,
  );
  const otherAudio =
    chosen !== undefined &&
    description !== undefined &&
    chosen.id !== defaultAudio(description)?.id;
  const direct = DIRECT.has(container) && !directFailed;
  if (direct && !otherAudio) return { kind: 'direct' };
  if (description === undefined || !description.remuxable) {
    // Nothing to repackage with: let the element try what it can.
    return container === 'mkv' || directFailed
      ? { kind: 'external', codecs: [] }
      : { kind: 'direct' };
  }

  const missing: string[] = [];
  const playable = (track: VideoTrack): boolean =>
    typeof track.codecString === 'string' && support[track.codec];
  const video = description.tracks.find((track) => track.kind === 'video');
  if (video !== undefined && !playable(video)) missing.push(video.codecName);

  const audioTracks = description.tracks.filter((track) => track.kind === 'audio');
  const preferred = chosen ?? defaultAudio(description);
  const convertible = (track: VideoTrack): boolean => track.transcodable && support.aac;
  // A track the person did not pick may be swapped for one that plays.
  const candidates =
    chosen === undefined && preferred !== undefined
      ? [preferred, ...audioTracks.filter((track) => track !== preferred)]
      : preferred === undefined
        ? []
        : [preferred];
  const audio = candidates.find(playable) ?? candidates.find(convertible);
  if (preferred !== undefined && audio === undefined) missing.push(preferred.codecName);
  if (missing.length > 0 || (video === undefined && audio === undefined)) {
    return { kind: 'external', codecs: missing };
  }

  const transcode = audio !== undefined && !playable(audio);
  const codecs = [video?.codecString, transcode ? AAC : audio?.codecString].filter(
    (codec): codec is string => typeof codec === 'string',
  );
  return {
    kind: 'remux',
    ...(video === undefined ? {} : { video: video.id }),
    ...(audio === undefined ? {} : { audio: audio.id }),
    transcode,
    mimeType: `video/mp4; codecs="${codecs.join(', ')}"`,
  };
}
