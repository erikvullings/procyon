import { afterEach, describe, expect, it, vi } from 'vitest';

import { joinExclusivePlayback, readAudioAutoplay, writeAudioAutoplay } from './audio-playback';

afterEach(() => localStorage.clear());

function player(): HTMLAudioElement {
  const audio = document.createElement('audio');
  audio.pause = vi.fn();
  return audio;
}

describe('audio autoplay preference', () => {
  it('is off until chosen, then remembered', () => {
    expect(readAudioAutoplay()).toBe(false);
    writeAudioAutoplay(true);
    expect(readAudioAutoplay()).toBe(true);
    writeAudioAutoplay(false);
    expect(readAudioAutoplay()).toBe(false);
  });
});

describe('exclusive audio playback', () => {
  it('pauses the other player when one starts', async () => {
    const first = player();
    const second = player();
    const leaveFirst = joinExclusivePlayback(first);
    const leaveSecond = joinExclusivePlayback(second);

    second.dispatchEvent(new Event('play'));

    await vi.waitFor(() => expect(first.pause).toHaveBeenCalled());
    expect(second.pause).not.toHaveBeenCalled();
    leaveFirst();
    leaveSecond();
  });

  it('pauses a player that leaves', () => {
    const audio = player();
    joinExclusivePlayback(audio)();
    expect(audio.pause).toHaveBeenCalledOnce();
  });
});
