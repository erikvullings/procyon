import type { WorkspaceClient } from '../../api/client/workspace-client';
import type { Location } from '../../models/location';
import type { VideoDescription, VideoSubtitle, VideoTrack } from '../../models/video';
import { defaultAudio, planVideo } from './video-plan';
import type { VideoCodecSupport } from './video-support';

export type VideoClient = Pick<
  WorkspaceClient,
  'mediaUrl' | 'describeVideo' | 'readVideoSubtitle' | 'readVideoSegment'
>;

/** A repackaged stream the player feeds itself from. */
export interface VideoRemuxStream {
  /** Changes when the stream does, so the player starts over. */
  readonly key: string;
  readonly mimeType: string;
  readonly durationSeconds: number;
  readonly fragmentStarts: readonly number[];
  readonly load: (part: number | undefined, signal: AbortSignal) => Promise<ArrayBuffer>;
}

export interface VideoAudioChoice {
  readonly id: number;
  readonly label: string;
}

/** A video the web view plays, either from the file itself or repackaged (tasks 0260, 0519). */
export interface FileViewerVideoContent {
  readonly kind: 'video';
  /** Set when the element reads the file itself. */
  readonly src?: string;
  readonly stream?: VideoRemuxStream;
  readonly subtitles?: readonly VideoSubtitle[];
  /** WebVTT text of one of `subtitles`. */
  readonly loadSubtitle?: (subtitle: VideoSubtitle, signal: AbortSignal) => Promise<string>;
  /** Filled for files with more than one audio track. */
  readonly audioTracks?: readonly VideoAudioChoice[];
  readonly audioTrack?: number;
}

/** A video that cannot be played here; it opens externally. */
export interface FileViewerExternalVideoContent {
  readonly kind: 'videoExternal';
  /** The codecs that are missing, when that is why. */
  readonly codecs?: readonly string[];
}

export interface VideoChoice {
  readonly audioTrack?: number;
  readonly directFailed?: boolean;
}

function audioLabel(track: VideoTrack, number: number): string {
  const described = [track.name, track.language].filter(Boolean).join(' · ');
  return `${described === '' ? number : described} (${track.codecName})`;
}

export async function videoContent(
  client: VideoClient,
  location: Location,
  extension: string,
  description: VideoDescription | undefined,
  support: VideoCodecSupport,
  choice: VideoChoice,
  signal: AbortSignal,
): Promise<FileViewerVideoContent | FileViewerExternalVideoContent> {
  const plan = planVideo({ extension, description, support, ...choice });
  if (plan.kind === 'external') {
    return {
      kind: 'videoExternal',
      ...(plan.codecs.length === 0 ? {} : { codecs: plan.codecs }),
    };
  }
  const audio = description?.tracks.filter((track) => track.kind === 'audio') ?? [];
  const playing =
    plan.kind === 'remux'
      ? plan.audio
      : description === undefined
        ? undefined
        : defaultAudio(description)?.id;
  const extras = {
    ...(description === undefined || description.subtitles.length === 0
      ? {}
      : {
          subtitles: description.subtitles,
          loadSubtitle: (subtitle: VideoSubtitle, request: AbortSignal) =>
            client.readVideoSubtitle(
              {
                location,
                ...(typeof subtitle.trackId === 'number' ? { trackId: subtitle.trackId } : {}),
                ...(subtitle.sidecar ? { sidecar: subtitle.sidecar } : {}),
              },
              request,
            ),
        }),
    // Switching tracks needs the file to be repackaged.
    ...(audio.length > 1 && description?.remuxable === true
      ? {
          audioTracks: audio.map((track, index) => ({
            id: track.id,
            label: audioLabel(track, index + 1),
          })),
          ...(playing === undefined ? {} : { audioTrack: playing }),
        }
      : {}),
  };
  if (plan.kind === 'direct') {
    return { kind: 'video', src: await client.mediaUrl(location, signal), ...extras };
  }
  const segment = {
    ...(plan.video === undefined ? {} : { video: plan.video }),
    ...(plan.audio === undefined ? {} : { audio: plan.audio }),
    transcode: plan.transcode,
  };
  return {
    kind: 'video',
    ...extras,
    stream: {
      key: `${plan.video}-${plan.audio}-${plan.transcode}`,
      mimeType: plan.mimeType,
      durationSeconds: description?.durationSeconds ?? 0,
      fragmentStarts: description?.fragmentStarts ?? [],
      load: (part, request) =>
        client.readVideoSegment(
          location,
          { ...segment, ...(part === undefined ? {} : { part }) },
          request,
        ),
    },
  };
}
