/**
 * Renaming or moving one note through Procyon (task 0531) first offers to update the links to it,
 * wherever the rename or move starts: inline rename, the move command or a drag.
 */
import type { Location } from '../../models';
import type { OperationsController } from '../operations/operations-controller';
import type { LinkOffer } from './note-tools';
import { isNoteName } from './notes-state';

export function lastSegment(location: Location): string {
  return location.uri.replace(/\/+$/, '').split('/').at(-1) ?? '';
}

function isNote(location: Location): boolean {
  try {
    return isNoteName(decodeURIComponent(lastSegment(location)));
  } catch {
    return false;
  }
}

export function withNoteLinkUpdates(
  delegate: OperationsController,
  offer: (from: Location, to: Location) => Promise<LinkOffer>,
): OperationsController {
  async function run(
    from: Location,
    to: Location,
    plain: () => ReturnType<OperationsController['rename']>,
  ): ReturnType<OperationsController['rename']> {
    const result = await offer(from, to);
    // A cancelled rename starts nothing, like a cancelled confirmation.
    return result.kind === 'plain' ? plain() : result.operation;
  }

  return {
    ...delegate,
    rename: (source, destination, signal) =>
      isNote(source)
        ? run(source, destination, () => delegate.rename(source, destination, signal))
        : delegate.rename(source, destination, signal),
    move: (sources, destination, signal, conflictPolicy) => {
      const plain = () => delegate.move(sources, destination, signal, conflictPolicy);
      const [source, ...others] = sources;
      if (source === undefined || others.length > 0 || !isNote(source)) return plain();
      const target = {
        ...destination,
        uri: `${destination.uri.replace(/\/+$/, '')}/${lastSegment(source)}`,
      };
      return run(source, target, plain);
    },
  };
}
