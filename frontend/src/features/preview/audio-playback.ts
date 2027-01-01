/** Playback behaviour of the viewer's audio player: the autoplay choice and one sound at a time. */
const AUTOPLAY_KEY = 'fm.viewerAudioAutoplay';
const PLAYBACK_CHANNEL = 'fm.viewerAudio';

/** Whether an opened audio file starts by itself; off unless the user ticked the box before. */
export function readAudioAutoplay(): boolean {
  try {
    return globalThis.localStorage?.getItem(AUTOPLAY_KEY) === 'true';
  } catch {
    return false;
  }
}

export function writeAudioAutoplay(autoplay: boolean): void {
  try {
    globalThis.localStorage?.setItem(AUTOPLAY_KEY, String(autoplay));
  } catch {
    // Without storage the choice is not remembered.
  }
}

/**
 * Pauses this player when another viewer's player starts, also one in a separate viewer window.
 * Returns the cleanup, which pauses this player and stops listening.
 */
export function joinExclusivePlayback(audio: HTMLAudioElement): () => void {
  const channel =
    typeof BroadcastChannel === 'undefined' ? undefined : new BroadcastChannel(PLAYBACK_CHANNEL);
  const announce = (): void => channel?.postMessage('playing');
  if (channel !== undefined) channel.onmessage = () => audio.pause();
  audio.addEventListener('play', announce);
  return () => {
    audio.removeEventListener('play', announce);
    channel?.close();
    audio.pause();
  };
}
