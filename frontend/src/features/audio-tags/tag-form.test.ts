import { describe, expect, it } from 'vitest';
import type { AudioTags } from '../../models';
import { buildEdit, parseFileName, sharedValue } from './tag-form';

const file = (name: string, tags: Partial<AudioTags> = {}): AudioTags => ({
  location: { providerId: 'local', uri: `file:///music/${encodeURIComponent(name)}` },
  readable: true,
  hasCover: false,
  ...tags,
});

describe('tag form', () => {
  it('shows a value only when every file has it', () => {
    const files = [file('a', { album: 'X', year: 2001 }), file('b', { album: 'X' })];

    expect(sharedValue(files, 'album')).toEqual({ mixed: false, value: 'X' });
    expect(sharedValue(files, 'year')).toEqual({ mixed: true, value: '' });
    expect(sharedValue(files, 'genre')).toEqual({ mixed: false, value: '' });
  });

  it('reads tags from a file name by pattern', () => {
    expect(parseFileName('{track} - {artist} - {title}', '03 - Ada - Engine - part 2.mp3')).toEqual(
      { track: 3, artist: 'Ada', title: 'Engine - part 2' },
    );
    expect(parseFileName('{track}. {title}', 'Engine.mp3')).toBeUndefined();
    expect(parseFileName('({year}) {album}', '(1843) Notes [live].flac')).toEqual({
      year: 1843,
      album: 'Notes [live]',
    });
  });

  it('changes only what was edited, and removes what was emptied', () => {
    const files = [file('a.mp3', { album: 'X' }), file('b.mp3', { album: 'Y' })];

    expect(buildEdit(files, { genre: 'Ambient', album: '', year: ' ' }, {})).toEqual({
      common: { genre: 'Ambient', clearFields: ['album', 'year'] },
    });
    expect(buildEdit(files, {}, {})).toEqual({ common: {} });
  });

  it('numbers tracks in selection order and takes names apart per file', () => {
    const files = [file('Ada - One.mp3'), file('nothing.mp3')];

    expect(buildEdit(files, {}, { numberTracks: true, pattern: '{artist} - {title}' })).toEqual({
      common: { trackTotal: 2 },
      perFile: [{ artist: 'Ada', title: 'One', track: 1 }, { track: 2 }],
    });
  });

  it('adds or removes the cover', () => {
    expect(buildEdit([file('a')], {}, { cover: 'aGk=' }).common).toEqual({ coverBase64: 'aGk=' });
    expect(buildEdit([file('a')], {}, { cover: null }).common).toEqual({
      clearFields: ['cover'],
    });
  });
});
