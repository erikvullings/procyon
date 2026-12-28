import m, { type FactoryComponent } from 'mithril';
import { t } from '../../i18n';
import type { VideoSubtitle } from '../../models/video';
import { MsePlayer } from './mse-player';
import type { FileViewerVideoContent } from './video-content';

export interface VideoViewAttrs {
  readonly name: string;
  readonly poster?: string;
  readonly content: FileViewerVideoContent;
  readonly onAudioTrack?: (id: number) => void;
  /** The element or the stream could not play. */
  readonly onPlaybackFailed?: () => void;
}

/** The video element with its subtitle and audio track menus (task 0519). */
export const VideoView: FactoryComponent<VideoViewAttrs> = () => {
  /** WebVTT object URLs by position in the subtitle list. */
  const loaded = new Map<number, string>();
  const requested = new Set<number>();
  const abort = new AbortController();
  let selected: number | undefined;
  let failedSubtitle = false;
  let position = 0;
  let element: HTMLVideoElement | undefined;
  let player: MsePlayer | undefined;
  let streamKey: string | undefined;

  function showSelected(): void {
    for (const track of element?.querySelectorAll('track') ?? []) {
      track.track.mode = track.dataset.index === String(selected) ? 'showing' : 'disabled';
    }
  }

  async function load(
    content: FileViewerVideoContent,
    subtitle: VideoSubtitle,
    index: number,
  ): Promise<void> {
    if (requested.has(index) || content.loadSubtitle === undefined) return;
    requested.add(index);
    try {
      const vtt = await content.loadSubtitle(subtitle, abort.signal);
      if (abort.signal.aborted) return;
      loaded.set(index, URL.createObjectURL(new Blob([vtt], { type: 'text/vtt' })));
    } catch {
      if (abort.signal.aborted) return;
      requested.delete(index);
      failedSubtitle = selected === index;
    }
    m.redraw();
  }

  /** (Re)connects the element to the stream the content describes. */
  function connect({ content, onPlaybackFailed }: VideoViewAttrs): void {
    const stream = content.stream;
    if (element === undefined || stream?.key === streamKey) return;
    player?.dispose();
    player = undefined;
    streamKey = stream?.key;
    if (stream === undefined) return;
    player = new MsePlayer(element, {
      mimeType: stream.mimeType,
      durationSeconds: stream.durationSeconds,
      fragmentStarts: stream.fragmentStarts,
      load: stream.load,
      onError: () => onPlaybackFailed?.(),
    });
  }

  return {
    oninit: ({ attrs }) => {
      // Files beside the video are small; tracks inside it wait until they are chosen.
      attrs.content.subtitles?.forEach((subtitle, index) => {
        if (subtitle.sidecar) void load(attrs.content, subtitle, index);
      });
    },
    onupdate: ({ attrs }) => connect(attrs),
    onremove: () => {
      abort.abort();
      player?.dispose();
      for (const url of loaded.values()) URL.revokeObjectURL(url);
    },
    view: ({ attrs }) => {
      const { content } = attrs;
      const subtitles = content.subtitles ?? [];
      const audio = content.audioTracks ?? [];
      return m('.fm-file-viewer-body.fm-file-viewer-body-video', [
        m(
          'video',
          {
            controls: true,
            autoplay: false,
            ...(content.src === undefined ? {} : { src: content.src }),
            ...(attrs.poster === undefined ? {} : { poster: attrs.poster }),
            'aria-label': attrs.name,
            oncreate: ({ dom }: m.VnodeDOM) => {
              element = dom as HTMLVideoElement;
              connect(attrs);
            },
            ontimeupdate: () => {
              position = element?.currentTime ?? 0;
            },
            // A changed stream or track continues where it was.
            onloadedmetadata: () => {
              if (element !== undefined && position > 0) element.currentTime = position;
            },
            onerror: () => {
              if (content.src !== undefined) attrs.onPlaybackFailed?.();
            },
          },
          subtitles
            .map((subtitle, index) => {
              const src = loaded.get(index);
              return src === undefined
                ? undefined
                : m('track', {
                    key: index,
                    kind: 'subtitles',
                    label: subtitle.label,
                    ...(subtitle.language ? { srclang: subtitle.language } : {}),
                    src,
                    'data-index': index,
                    oncreate: showSelected,
                  });
            })
            .filter((track) => track !== undefined),
        ),
        subtitles.length === 0 && audio.length === 0
          ? undefined
          : m('.fm-file-viewer-video-tracks', [
              subtitles.length === 0
                ? undefined
                : m('label', [
                    t('viewer', 'videoSubtitles'),
                    m(
                      'select.browser-default.fm-video-subtitle-select',
                      {
                        value: selected === undefined ? '' : String(selected),
                        onchange: (event: Event) => {
                          const value = (event.target as HTMLSelectElement).value;
                          selected = value === '' ? undefined : Number(value);
                          failedSubtitle = false;
                          const subtitle = selected === undefined ? undefined : subtitles[selected];
                          if (subtitle !== undefined && selected !== undefined) {
                            void load(content, subtitle, selected);
                          }
                          showSelected();
                        },
                      },
                      [
                        m('option', { value: '' }, t('viewer', 'videoSubtitlesOff')),
                        ...subtitles.map((subtitle, index) =>
                          m('option', { value: String(index) }, subtitle.label),
                        ),
                      ],
                    ),
                  ]),
              audio.length === 0
                ? undefined
                : m('label', [
                    t('viewer', 'videoAudioTrack'),
                    m(
                      'select.browser-default.fm-video-audio-select',
                      {
                        value: String(content.audioTrack ?? ''),
                        onchange: (event: Event) =>
                          attrs.onAudioTrack?.(Number((event.target as HTMLSelectElement).value)),
                      },
                      audio.map((track) => m('option', { value: String(track.id) }, track.label)),
                    ),
                  ]),
              failedSubtitle
                ? m('span.fm-file-viewer-video-error', t('viewer', 'videoSubtitleFailed'))
                : undefined,
            ]),
      ]);
    },
  };
};
