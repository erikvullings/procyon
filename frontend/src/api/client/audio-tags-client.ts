import type { AudioTags, Location } from '../../models';

/** Audio tags (task 0538); changes run as `editAudioTags` operations. */
export interface AudioTagsClient {
  /** At most 500 files. */
  readAudioTags(locations: readonly Location[]): Promise<AudioTags[]>;
  /** Saves the embedded cover as a new file beside the audio file. */
  extractAudioCover(location: Location): Promise<Location>;
}
