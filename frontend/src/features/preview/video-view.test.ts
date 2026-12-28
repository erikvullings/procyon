import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { HttpFileManagerClient } from '../../api/client/http-file-manager-client';
import { t } from '../../i18n';
import { videoContent } from './video-content';
import { detectVideoCodecSupport } from './video-support';
import { VideoView } from './video-view';

const location = { providerId: 'local' as never, uri: 'file:///videos/film.mkv' };
const sidecar = { providerId: 'local' as never, uri: 'file:///videos/film.srt' };
const h264AndAac = detectVideoCodecSupport((type) => /avc1|mp4a\.40/.test(type));

const description = {
  remuxable: true,
  durationSeconds: 6,
  fragmentStarts: [0, 2, 4],
  tracks: [
    {
      id: 1,
      kind: 'video',
      codec: 'h264',
      codecName: 'H.264',
      codecString: 'avc1.640028',
      default: true,
      transcodable: false,
    },
    {
      id: 2,
      kind: 'audio',
      codec: 'aac',
      codecName: 'AAC',
      codecString: 'mp4a.40.2',
      default: true,
      transcodable: false,
    },
  ],
  subtitles: [{ label: 'SRT', sidecar }],
};

function json(body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status: 200,
    headers: { 'content-type': 'application/json' },
  });
}

describe('video playback in the HTTP runtime', () => {
  let root: HTMLElement;

  beforeEach(() => {
    root = document.createElement('div');
    document.body.appendChild(root);
    URL.createObjectURL = vi.fn(() => 'blob:subtitle');
    URL.revokeObjectURL = vi.fn();
  });

  afterEach(() => {
    m.mount(root, null);
    root.remove();
    vi.unstubAllGlobals();
  });

  it('streams an H.264/AAC MKV as fMP4 parts and shows its SRT sidecar as a track', async () => {
    const requested: string[] = [];
    vi.stubGlobal(
      'fetch',
      vi.fn((input: RequestInfo | URL) => {
        const url = String(input);
        requested.push(url);
        if (url.includes('/video/describe')) return Promise.resolve(json(description));
        if (url.includes('/video/subtitle')) return Promise.resolve(json({ vtt: 'WEBVTT\n' }));
        return Promise.resolve(new Response(new Uint8Array([1, 2]), { status: 200 }));
      }),
    );
    const client = new HttpFileManagerClient();
    const signal = new AbortController().signal;
    const content = await videoContent(
      client,
      location,
      'mkv',
      await client.describeVideo(location, signal),
      h264AndAac,
      {},
      signal,
    );
    if (content.kind !== 'video' || content.stream === undefined) {
      throw new Error('expected a repackaged stream');
    }
    expect(content.stream.mimeType).toBe('video/mp4; codecs="avc1.640028, mp4a.40.2"');
    await content.stream.load(1, signal);
    expect(requested.at(-1)).toContain('/api/v1/media/video-segment?video=1&audio=2&part=1');

    // The element is not fed here (no MediaSource in the test DOM).
    const { stream: _stream, ...shown } = content;
    m.mount(root, { view: () => m(VideoView, { name: 'film.mkv', content: shown }) });
    await vi.waitFor(() => {
      m.redraw.sync();
      expect(root.querySelector('track')?.getAttribute('label')).toBe('SRT');
    });
    expect(root.querySelector('.fm-video-subtitle-select')).not.toBeNull();
    expect(root.textContent).toContain(t('viewer', 'videoSubtitles'));
  });
});
