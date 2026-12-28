import { t } from '../../i18n';
import type { Connection, Location, Volume } from '../../models';
import type { FavouriteLocation } from '../../models/settings';
import { isBrowsable, remoteRootLocation } from '../connections/connections-model';
import type { TreeNodeInput } from './directory-tree-state';

/** The provider id of a group heading, which no real location has. */
export const TREE_GROUP_PROVIDER = 'tree-group';

export interface AllLocationsSources {
  readonly favourites: readonly FavouriteLocation[];
  readonly volumes: readonly Volume[];
  readonly connections: readonly Connection[];
  /** Where the workspace's tabs are; archives among them are listed. */
  readonly openLocations: readonly Location[];
}

function fileName(uri: string): string {
  const last = uri.replace(/\/+$/u, '').split('/').at(-1) ?? uri;
  try {
    return decodeURIComponent(last).split('/').at(-1) ?? last;
  } catch {
    return last;
  }
}

/** The top folder of every archive among `locations`, each once. */
export function archiveRootLocations(locations: readonly Location[]): TreeNodeInput[] {
  const roots = new Map<string, TreeNodeInput>();
  for (const location of locations) {
    const separator = location.uri.lastIndexOf('!');
    if (location.providerId !== 'archive' || separator < 0) continue;
    const archive = location.uri.slice(0, separator);
    const uri = `${archive}!/`;
    roots.set(uri, {
      location: { providerId: location.providerId, uri },
      name: fileName(archive.replace(/^archive:\/\//u, '')),
    });
  }
  return [...roots.values()];
}

function group(id: string, name: string, children: readonly TreeNodeInput[]): TreeNodeInput {
  return {
    location: { providerId: TREE_GROUP_PROVIDER, uri: `${TREE_GROUP_PROVIDER}://${id}` },
    name,
    children,
  };
}

/** The top level of the all-locations tree. */
export function allLocationGroups(sources: AllLocationsSources): TreeNodeInput[] {
  return [
    group(
      'favourites',
      t('tree', 'favourites'),
      sources.favourites.map(({ label, location }) => ({ name: label, location })),
    ),
    group('volumes', t('pane', 'volumes'), sources.volumes),
    group(
      'connections',
      t('tree', 'connections'),
      sources.connections.filter(isBrowsable).map((connection) => ({
        name: connection.name,
        location: remoteRootLocation(connection),
      })),
    ),
    group('archives', t('tree', 'openArchives'), archiveRootLocations(sources.openLocations)),
  ];
}
