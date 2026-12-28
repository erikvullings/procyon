import type { FontInfo, Location } from '../../models';

/** Read-only previews of document-like files that the backend has to parse (task 0520). */
export interface DocumentPreviewClient {
  /** Names and coverage of a TrueType, OpenType, WOFF or WOFF2 file. */
  readFontInfo(location: Location, signal?: AbortSignal): Promise<FontInfo>;
}
