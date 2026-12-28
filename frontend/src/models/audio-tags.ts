/** Audio tags (task 0538). */
import type { Location } from './location';

export interface AudioTags {
  location: Location;
  readable: boolean;
  title?: string;
  artist?: string;
  albumArtist?: string;
  album?: string;
  genre?: string;
  comment?: string;
  composer?: string;
  year?: number;
  track?: number;
  trackTotal?: number;
  disc?: number;
  discTotal?: number;
  hasCover: boolean;
}

export type AudioTagTextField =
  | 'title'
  | 'artist'
  | 'albumArtist'
  | 'album'
  | 'genre'
  | 'comment'
  | 'composer';

export type AudioTagNumberField = 'year' | 'track' | 'trackTotal' | 'disc' | 'discTotal';

export type AudioTagField = AudioTagTextField | AudioTagNumberField;

/** The changes to one file: absent fields stay, `clearFields` removes. */
export type AudioTagChanges = Partial<Record<AudioTagTextField, string>> &
  Partial<Record<AudioTagNumberField, number>> & {
    coverBase64?: string;
    clearFields?: (AudioTagField | 'cover')[];
  };

export interface AudioTagEdit {
  common: AudioTagChanges;
  /** One entry per source, in order; absent when all files are alike. */
  perFile?: AudioTagChanges[];
  backupOriginal: boolean;
}
