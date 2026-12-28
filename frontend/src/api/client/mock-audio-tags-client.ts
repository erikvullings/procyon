import type { AudioTags, Location } from '../../models';
import type { AudioTagsClient } from './audio-tags-client';

/** Made-up tags from the file names: enough to try the editor. */
export class MockAudioTagsClient implements AudioTagsClient {
  readAudioTags(locations: readonly Location[]): Promise<AudioTags[]> {
    return Promise.resolve(
      locations.map((location, index) => ({
        location,
        readable: true,
        title: decodeURIComponent(location.uri.split('/').pop() ?? ''),
        album: 'Mock album',
        track: index + 1,
        hasCover: index === 0,
      })),
    );
  }

  extractAudioCover(location: Location): Promise<Location> {
    return Promise.resolve({ ...location, uri: `${location.uri}%20cover.jpg` });
  }
}
