import type { Location } from '../../models';
import type { OperationsController } from '../operations/operations-controller';

/**
 * Makes file operations on a RAW+JPEG tile act on both files (task 0518): `expand` adds the
 * hidden partners before any confirmation, so the dialogs count them.
 */
export function withPairPartners(
  delegate: OperationsController,
  expand: (sources: readonly Location[]) => readonly Location[],
): OperationsController {
  return {
    ...delegate,
    copy: (sources, ...rest) => delegate.copy(expand(sources), ...rest),
    move: (sources, ...rest) => delegate.move(expand(sources), ...rest),
    trash: (sources, signal) => delegate.trash(expand(sources), signal),
    delete: (sources, ...rest) => delegate.delete(expand(sources), ...rest),
    pack: (sources, ...rest) => delegate.pack(expand(sources), ...rest),
  };
}
