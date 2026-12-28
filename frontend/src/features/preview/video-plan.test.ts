import { describe, expect, it } from 'vitest';
import type { VideoDescription, VideoTrack } from '../../models/video';
import { planVideo } from './video-plan';
import { detectVideoCodecSupport } from './video-support';

/** A web view that plays H.264 and AAC only. */
const support = detectVideoCodecSupport((type) => /avc1|mp4a\.40/.test(type));

function track(id: number, kind: VideoTrack['kind'], codec: VideoTrack['codec']): VideoTrack {
  const strings: Partial<Record<VideoTrack['codec'], string>> = {
    h264: 'avc1.640028',
    hevc: 'hvc1.1.6.L93.B0',
    aac: 'mp4a.40.2',
    ac3: 'ac-3',
  };
  return {
    id,
    kind,
    codec,
    codecName: codec.toUpperCase(),
    ...(strings[codec] === undefined ? {} : { codecString: strings[codec] }),
    default: id <= 2,
    transcodable: false,
  };
}

function description(...tracks: VideoTrack[]): VideoDescription {
  return { remuxable: true, durationSeconds: 6, fragmentStarts: [0], tracks, subtitles: [] };
}

const video = track(1, 'video', 'h264');

describe('planVideo', () => {
  it('repackages an H.264/AAC MKV', () => {
    const plan = planVideo({
      extension: 'MKV',
      description: description(video, track(2, 'audio', 'aac')),
      support,
    });
    expect(plan).toEqual({
      kind: 'remux',
      video: 1,
      audio: 2,
      transcode: false,
      mimeType: 'video/mp4; codecs="avc1.640028, mp4a.40.2"',
    });
  });

  it('plays MP4 directly until another audio track is picked or the element fails', () => {
    const request = {
      extension: 'mp4',
      description: description(video, track(2, 'audio', 'aac'), track(3, 'audio', 'aac')),
      support,
    };
    expect(planVideo(request).kind).toBe('direct');
    expect(planVideo({ ...request, audioTrack: 2 }).kind).toBe('direct');
    expect(planVideo({ ...request, audioTrack: 3 })).toMatchObject({ kind: 'remux', audio: 3 });
    expect(planVideo({ ...request, directFailed: true })).toMatchObject({ kind: 'remux' });
  });

  it('names the codecs that cannot be played', () => {
    const plan = planVideo({
      extension: 'mkv',
      description: description(track(1, 'video', 'hevc'), track(2, 'audio', 'ac3')),
      support,
    });
    expect(plan).toEqual({ kind: 'external', codecs: ['HEVC', 'AC3'] });
  });

  it('prefers a playable audio track over converting, and converts when allowed', () => {
    const ac3 = { ...track(2, 'audio', 'ac3'), transcodable: true };
    expect(
      planVideo({
        extension: 'mkv',
        description: description(video, ac3, track(3, 'audio', 'aac')),
        support,
      }),
    ).toMatchObject({ audio: 3, transcode: false });
    expect(
      planVideo({ extension: 'mkv', description: description(video, ac3), support }),
    ).toMatchObject({
      audio: 2,
      transcode: true,
      mimeType: 'video/mp4; codecs="avc1.640028, mp4a.40.2"',
    });
  });

  it('falls back to the old behaviour without a description', () => {
    expect(planVideo({ extension: 'mkv', description: undefined, support }).kind).toBe('external');
    expect(planVideo({ extension: 'mov', description: undefined, support }).kind).toBe('direct');
    expect(
      planVideo({ extension: 'mov', description: undefined, support, directFailed: true }).kind,
    ).toBe('external');
  });
});
