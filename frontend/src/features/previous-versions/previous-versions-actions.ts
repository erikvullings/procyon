import type { KeyChord, Location, PreviousVersionsResult } from '../../models';

/** Lists the earlier copies of the selected file or folder kept in storage snapshots (task 0534). */
export const PREVIOUS_VERSIONS_ACTION_ID = 'client.previousVersions';

export const PREVIOUS_VERSIONS_SHORTCUT: KeyChord = { key: 'V', alt: true, shift: true };

/** What the dialog looks up. */
export interface PreviousVersionsDialogRequest {
  readonly location: Location;
  readonly name: string;
}

type Version = PreviousVersionsResult['versions'][number];

/**
 * Where "Show" takes a pane: a folder copy opens itself, a file copy opens the snapshot folder
 * that holds it (the file stays selectable there and can be copied out or compared).
 */
export function showLocation(version: Version): Location {
  if (version.isDirectory) return version.location;
  const uri = version.location.uri;
  const cut = uri.lastIndexOf('/');
  return {
    providerId: version.location.providerId,
    uri: cut > 'file://'.length ? uri.slice(0, cut) : uri,
  };
}
