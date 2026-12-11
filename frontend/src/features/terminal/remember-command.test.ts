import { describe, expect, it } from 'vitest';
import { rememberOutput } from './remember-command';

describe('/remember', () => {
  it('stores the trimmed words', async () => {
    const stored: string[] = [];
    const out = await rememberOutput(async (words) => void stored.push(words), '  use full paths ');
    expect(stored).toEqual(['use full paths']);
    expect(out.notice).toBe(false);
  });

  it('asks for words, and reports unsupported hosts and failures as notices', async () => {
    const stored: string[] = [];
    const remember = async (words: string) => void stored.push(words);
    expect((await rememberOutput(remember, '   ')).notice).toBe(true);
    expect(stored).toEqual([]);
    expect((await rememberOutput(undefined, 'x')).notice).toBe(true);
    const failing = await rememberOutput(async () => {
      throw new Error('Learning is off');
    }, 'x');
    expect(failing).toEqual({ lines: ['Learning is off'], notice: true });
  });
});
