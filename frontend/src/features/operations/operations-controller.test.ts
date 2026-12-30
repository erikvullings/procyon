import { beforeEach, describe, expect, it, vi } from 'vitest';

import { MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import type { Location } from '../../models';
import {
  createOperationsController,
  type OperationConfirmationDecision,
  type OperationsController,
  withActiveSourceGuard,
  withOperationConfirmation,
  withPermanentDeleteConfirmation,
} from './operations-controller';

const src: Location = { providerId: 'local', uri: 'file:///src/a.txt' };
const src2: Location = { providerId: 'local', uri: 'file:///src/b.txt' };
const dest: Location = { providerId: 'local', uri: 'file:///dst/' };

describe('OperationsController', () => {
  let client: MockFileManagerClient;
  let controller: OperationsController;

  beforeEach(() => {
    client = new MockFileManagerClient();
    vi.spyOn(client, 'startOperation');
    controller = createOperationsController(client);
  });

  it('copy calls startOperation with type copy and conflictPolicy ask', async () => {
    await controller.copy([src], dest);
    expect(client.startOperation).toHaveBeenCalledWith(
      { type: 'copy', sources: [src], destination: dest, conflictPolicy: 'ask' },
      undefined,
    );
  });

  it('copy asks for verification only when the user turned it on', async () => {
    window.localStorage.setItem('fm.verifyCopiedFiles', 'true');
    try {
      await controller.copy([src], dest);
      await controller.move([src], dest);
    } finally {
      window.localStorage.removeItem('fm.verifyCopiedFiles');
    }
    expect(client.startOperation).toHaveBeenNthCalledWith(
      1,
      {
        type: 'copy',
        sources: [src],
        destination: dest,
        conflictPolicy: 'ask',
        verifyTransfer: true,
      },
      undefined,
    );
    expect(client.startOperation).toHaveBeenNthCalledWith(
      2,
      { type: 'move', sources: [src], destination: dest, conflictPolicy: 'ask' },
      undefined,
    );
  });

  it('copy asks to leave modification times alone only when the user turned keeping them off', async () => {
    window.localStorage.setItem('fm.keepModifiedTimes', 'false');
    try {
      await controller.copy([src], dest);
    } finally {
      window.localStorage.removeItem('fm.keepModifiedTimes');
    }
    expect(client.startOperation).toHaveBeenCalledWith(
      {
        type: 'copy',
        sources: [src],
        destination: dest,
        conflictPolicy: 'ask',
        keepModifiedTimes: false,
      },
      undefined,
    );
  });

  it('asks for Windows streams and permissions only when the user ticked the box', async () => {
    window.localStorage.setItem('fm.keepWindowsMetadata', 'true');
    try {
      await controller.copy([src], dest);
    } finally {
      window.localStorage.removeItem('fm.keepWindowsMetadata');
    }
    expect(client.startOperation).toHaveBeenCalledWith(
      {
        type: 'copy',
        sources: [src],
        destination: dest,
        conflictPolicy: 'ask',
        keepWindowsMetadata: true,
      },
      undefined,
    );
  });

  it('move calls startOperation with type move', async () => {
    await controller.move([src, src2], dest);
    expect(client.startOperation).toHaveBeenCalledWith(
      { type: 'move', sources: [src, src2], destination: dest, conflictPolicy: 'ask' },
      undefined,
    );
  });

  it('changeAttributes starts a changeAttributes operation carrying the change and scope', async () => {
    const attributeChange = {
      change: { mode: 0o640, modeMask: 0o770 },
      recursive: true,
      scope: 'filesOnly' as const,
    };
    await controller.changeAttributes([src, src2], attributeChange);
    expect(client.startOperation).toHaveBeenCalledWith(
      { type: 'changeAttributes', sources: [src, src2], conflictPolicy: 'ask', attributeChange },
      undefined,
    );
  });

  it('splitFile starts a splitFile operation with the options and optional destination', async () => {
    const split = { partSizeBytes: 1024, writeManifest: true };
    await controller.splitFile([src], split, dest);
    expect(client.startOperation).toHaveBeenCalledWith(
      {
        type: 'splitFile',
        sources: [src],
        conflictPolicy: 'ask',
        splitFile: split,
        destination: dest,
      },
      undefined,
    );
    await controller.splitFile([src], split);
    expect(client.startOperation).toHaveBeenLastCalledWith(
      { type: 'splitFile', sources: [src], conflictPolicy: 'ask', splitFile: split },
      undefined,
    );
  });

  it('combineFiles starts a combineFiles operation with optional destination and name', async () => {
    await controller.combineFiles([src, src2], dest, 'whole.bin');
    expect(client.startOperation).toHaveBeenCalledWith(
      {
        type: 'combineFiles',
        sources: [src, src2],
        conflictPolicy: 'ask',
        destination: dest,
        name: 'whole.bin',
      },
      undefined,
    );
    await controller.combineFiles([src]);
    expect(client.startOperation).toHaveBeenLastCalledWith(
      { type: 'combineFiles', sources: [src], conflictPolicy: 'ask' },
      undefined,
    );
  });

  it('trash calls startOperation with type trash and no destination', async () => {
    await controller.trash([src]);
    expect(client.startOperation).toHaveBeenCalledWith(
      { type: 'trash', sources: [src], conflictPolicy: 'ask' },
      undefined,
    );
  });

  it('delete passes permanentDeleteConfirmed and overrideReadOnly', async () => {
    await controller.delete([src], true, false);
    expect(client.startOperation).toHaveBeenCalledWith(
      {
        type: 'delete',
        sources: [src],
        conflictPolicy: 'ask',
        permanentDeleteConfirmed: true,
        overrideReadOnly: false,
      },
      undefined,
    );
  });

  it('does not queue a second confirmation for the same pending delete', async () => {
    let answer: ((accepted: boolean) => void) | undefined;
    const confirm = vi.fn(
      () =>
        new Promise<boolean>((resolve) => {
          answer = resolve;
        }),
    );
    const guarded = withActiveSourceGuard(
      withPermanentDeleteConfirmation(controller, confirm),
      () => [],
    );
    const first = guarded.delete([src], false, false);
    const second = guarded.delete([src], false, false);
    expect(confirm).toHaveBeenCalledOnce();
    answer?.(false);
    await Promise.all([first, second]);
    expect(client.startOperation).not.toHaveBeenCalled();
  });

  it('blocks overlapping copy and move while a source is awaiting confirmation', async () => {
    let answer: ((decision: OperationConfirmationDecision) => void) | undefined;
    const guarded = withActiveSourceGuard(
      withOperationConfirmation(
        controller,
        () => true,
        () =>
          new Promise<OperationConfirmationDecision>((resolve) => {
            answer = resolve;
          }),
      ),
      () => [],
    );
    const first = guarded.copy([src], dest);
    const second = await guarded.move([src], dest);
    expect(second).toBeUndefined();
    answer?.(undefined);
    await first;
    expect(client.startOperation).not.toHaveBeenCalled();
  });

  it('reuses a running job without prompting again for a descendant path', async () => {
    const existing = await controller.delete([src], true, false);
    if (existing === undefined) throw new Error('mock operation missing');
    const confirm = vi.fn(() => Promise.resolve(true));
    const guarded = withActiveSourceGuard(
      withPermanentDeleteConfirmation(controller, confirm),
      () => [{ ...existing, state: 'running' }],
    );
    const descendant = { ...src, uri: `${src.uri}/nested` };
    expect(await guarded.delete([descendant], false, false)).toBeDefined();
    expect(confirm).not.toHaveBeenCalled();
    expect(client.startOperation).toHaveBeenCalledTimes(1);
  });

  it('extract copies the archive contents, not the archive file, into the destination', async () => {
    const root: Location = { providerId: 'archive', uri: 'archive:///src/a.zip!/' };
    const inner: Location[] = [
      { providerId: 'archive', uri: 'archive:///src/a.zip!/one.txt' },
      { providerId: 'archive', uri: 'archive:///src/a.zip!/dir' },
    ];
    const listArchiveRoot = vi.fn(async () => inner);
    const extracting = createOperationsController(client, listArchiveRoot);
    await extracting.extract(root, dest);
    expect(listArchiveRoot).toHaveBeenCalledWith(root, undefined);
    expect(client.startOperation).toHaveBeenCalledWith(
      { type: 'copy', sources: inner, destination: dest, conflictPolicy: 'ask' },
      undefined,
    );
  });

  it('extract starts nothing for an empty archive', async () => {
    const root: Location = { providerId: 'archive', uri: 'archive:///src/a.zip!/' };
    const extracting = createOperationsController(client, async () => []);
    expect(await extracting.extract(root, dest)).toBeUndefined();
    expect(client.startOperation).not.toHaveBeenCalled();
  });

  it('pack uses type createArchive when moveSources is false', async () => {
    await controller.pack([src], dest, false, 'zip', 5);
    expect(client.startOperation).toHaveBeenCalledWith(
      {
        type: 'createArchive',
        sources: [src],
        destination: dest,
        conflictPolicy: 'ask',
        archiveFormat: 'zip',
        archiveCompressionLevel: 5,
        archiveOptions: undefined,
      },
      undefined,
    );
  });

  it('pack uses type moveToArchive when moveSources is true', async () => {
    await controller.pack([src], dest, true, 'sevenZip');
    expect(client.startOperation).toHaveBeenCalledWith(
      {
        type: 'moveToArchive',
        sources: [src],
        destination: dest,
        conflictPolicy: 'ask',
        archiveFormat: 'sevenZip',
        archiveCompressionLevel: undefined,
        archiveOptions: undefined,
      },
      undefined,
    );
  });

  it('createDirectory passes name and createIntermediateDirectories false', async () => {
    await controller.createDirectory(dest, 'new-folder');
    expect(client.startOperation).toHaveBeenCalledWith(
      {
        type: 'createDirectory',
        sources: [],
        destination: dest,
        conflictPolicy: 'ask',
        name: 'new-folder',
        createIntermediateDirectories: false,
      },
      undefined,
    );
  });

  it('createDirectory explicitly enables intermediate directories for a nested path', async () => {
    await controller.createDirectory(dest, 'parent/child', true);
    expect(client.startOperation).toHaveBeenCalledWith(
      {
        type: 'createDirectory',
        sources: [],
        destination: dest,
        conflictPolicy: 'ask',
        name: 'parent/child',
        createIntermediateDirectories: true,
      },
      undefined,
    );
  });

  it('createFile passes name and no sources', async () => {
    await controller.createFile(dest, 'new-file.txt');
    expect(client.startOperation).toHaveBeenCalledWith(
      {
        type: 'createFile',
        sources: [],
        destination: dest,
        conflictPolicy: 'ask',
        name: 'new-file.txt',
      },
      undefined,
    );
  });

  it('createLink passes the target as source, name and link choice', async () => {
    const target = { ...dest, uri: 'file:///tmp/target.txt' };
    await controller.createLink(target, dest, 'target link', {
      kind: 'symbolicLink',
      targetStyle: 'relative',
    });
    expect(client.startOperation).toHaveBeenCalledWith(
      {
        type: 'createLink',
        sources: [target],
        destination: dest,
        conflictPolicy: 'ask',
        name: 'target link',
        link: { kind: 'symbolicLink', targetStyle: 'relative' },
      },
      undefined,
    );
  });

  it('duplicate calls startOperation with type duplicate and no destination', async () => {
    await controller.duplicate([src]);
    expect(client.startOperation).toHaveBeenCalledWith(
      { type: 'duplicate', sources: [src], conflictPolicy: 'ask' },
      undefined,
    );
  });

  it('rename uses sources array and single destination', async () => {
    const renamedDest: Location = { ...src, uri: 'file:///src/renamed.txt' };
    await controller.rename(src, renamedDest);
    expect(client.startOperation).toHaveBeenCalledWith(
      { type: 'rename', sources: [src], destination: renamedDest, conflictPolicy: 'ask' },
      undefined,
    );
  });

  it('multiRename asks for a partial batch only when allowed (task 0524)', async () => {
    const dest1: Location = { ...src, uri: 'file:///src/x.txt' };
    await controller.multiRename([src], [dest1], undefined, { allowPartial: true });
    expect(client.startOperation).toHaveBeenCalledWith(
      {
        type: 'rename',
        sources: [src],
        destinations: [dest1],
        conflictPolicy: 'ask',
        allowPartial: true,
      },
      undefined,
    );
  });

  it('multiRename passes parallel sources and destinations arrays', async () => {
    const dest1: Location = { ...src, uri: 'file:///src/x.txt' };
    const dest2: Location = { ...src2, uri: 'file:///src/y.txt' };
    await controller.multiRename([src, src2], [dest1, dest2]);
    expect(client.startOperation).toHaveBeenCalledWith(
      {
        type: 'rename',
        sources: [src, src2],
        destinations: [dest1, dest2],
        conflictPolicy: 'ask',
      },
      undefined,
    );
  });

  it('forwards an AbortSignal to the client', async () => {
    const signal = new AbortController().signal;
    await controller.copy([src], dest, signal);
    expect(client.startOperation).toHaveBeenCalledWith(expect.any(Object), signal);
  });

  it('waits for confirmation before copy, move, and trash', async () => {
    const confirm = vi.fn().mockResolvedValue('ask');
    const guarded = withOperationConfirmation(controller, () => true, confirm);

    await guarded.copy([src], dest);
    await guarded.move([src2], dest);
    await guarded.trash([src]);

    expect(confirm).toHaveBeenNthCalledWith(1, {
      kind: 'copy',
      sources: [src],
      destination: dest,
    });
    expect(confirm).toHaveBeenNthCalledWith(2, {
      kind: 'move',
      sources: [src2],
      destination: dest,
    });
    expect(confirm).toHaveBeenNthCalledWith(3, { kind: 'trash', sources: [src] });
    expect(client.startOperation).toHaveBeenCalledTimes(3);
  });

  it('tells the confirmation which sidecars travel along, and survives a failed lookup', async () => {
    const companions = {
      primaryCount: 1,
      companions: [{ primary: src, location: { ...src, uri: `${src.uri}.xmp` } }],
    };
    const confirm = vi.fn().mockResolvedValue('ask');
    const guarded = withOperationConfirmation(
      controller,
      () => true,
      confirm,
      undefined,
      () => Promise.resolve(companions),
    );
    const failing = withOperationConfirmation(
      controller,
      () => true,
      confirm,
      undefined,
      () => Promise.reject(new Error('offline')),
    );

    await guarded.trash([src]);
    await failing.trash([src2]);

    expect(confirm).toHaveBeenNthCalledWith(1, { kind: 'trash', sources: [src], companions });
    expect(confirm).toHaveBeenNthCalledWith(2, { kind: 'trash', sources: [src2] });
  });

  it('names the sidecars in the permanent delete confirmation', async () => {
    const sidecar = { ...src, uri: `${src.uri}.xmp` };
    const confirm = vi.fn().mockResolvedValue(true);
    const guarded = withPermanentDeleteConfirmation(controller, confirm, () =>
      Promise.resolve({ primaryCount: 1, companions: [{ primary: src, location: sidecar }] }),
    );

    await guarded.delete([src], false, false);

    expect(confirm).toHaveBeenCalledWith([src, sidecar]);
    expect(client.startOperation).toHaveBeenCalledWith(
      expect.objectContaining({ type: 'delete', sources: [src] }),
      undefined,
    );
  });

  it('asks once with the existing names and starts the job with the chosen policy', async () => {
    const conflicts = { names: ['report.pdf'], complete: true };
    const findConflicts = vi.fn().mockResolvedValue(conflicts);
    const confirm = vi.fn().mockResolvedValue('renameNew');
    const guarded = withOperationConfirmation(controller, () => true, confirm, findConflicts);

    await guarded.copy([src], dest);

    expect(findConflicts).toHaveBeenCalledWith([src], dest, undefined);
    expect(confirm).toHaveBeenCalledWith({
      kind: 'copy',
      sources: [src],
      destination: dest,
      conflicts,
    });
    expect(client.startOperation).toHaveBeenCalledWith(
      expect.objectContaining({ type: 'copy', conflictPolicy: 'renameNew' }),
      undefined,
    );
  });

  it('confirms without conflicts when none exist or the lookup fails', async () => {
    const confirm = vi.fn().mockResolvedValue('ask');
    const none = withOperationConfirmation(
      controller,
      () => true,
      confirm,
      () => Promise.resolve({ names: [], complete: true }),
    );
    const failing = withOperationConfirmation(
      controller,
      () => true,
      confirm,
      () => Promise.reject(new Error('offline')),
    );

    await none.move([src], dest);
    await failing.move([src2], dest);

    expect(confirm).toHaveBeenNthCalledWith(1, { kind: 'move', sources: [src], destination: dest });
    expect(confirm).toHaveBeenNthCalledWith(2, {
      kind: 'move',
      sources: [src2],
      destination: dest,
    });
    expect(client.startOperation).toHaveBeenCalledWith(
      expect.objectContaining({ type: 'move', conflictPolicy: 'ask' }),
      undefined,
    );
  });

  it('skips the lookup and dialog when the caller already chose a policy', async () => {
    const findConflicts = vi.fn();
    const confirm = vi.fn();
    const guarded = withOperationConfirmation(controller, () => true, confirm, findConflicts);

    await guarded.copy([src], dest, undefined, 'overwrite');

    expect(findConflicts).not.toHaveBeenCalled();
    expect(confirm).not.toHaveBeenCalled();
    expect(client.startOperation).toHaveBeenCalledWith(
      expect.objectContaining({ conflictPolicy: 'overwrite' }),
      undefined,
    );
  });

  it('does not start a declined or disabled confirmation', async () => {
    const confirm = vi.fn().mockResolvedValue(undefined);
    const guarded = withOperationConfirmation(controller, () => true, confirm);

    await expect(guarded.copy([src], dest)).resolves.toBeUndefined();
    expect(client.startOperation).not.toHaveBeenCalled();

    const unguarded = withOperationConfirmation(controller, () => false, confirm);
    await unguarded.copy([src], dest);
    expect(confirm).toHaveBeenCalledOnce();
    expect(client.startOperation).toHaveBeenCalledOnce();
  });

  it('confirms permanent delete before submitting the job, without waiting for planning', async () => {
    let decide: ((confirmed: boolean) => void) | undefined;
    const confirm = vi.fn(
      () =>
        new Promise<boolean>((resolve) => {
          decide = resolve;
        }),
    );
    const guarded = withPermanentDeleteConfirmation(controller, confirm);
    const operation = guarded.delete([src], false, false);
    expect(confirm).toHaveBeenCalledWith([src]);
    expect(client.startOperation).not.toHaveBeenCalled();

    decide?.(true);
    await operation;
    expect(client.startOperation).toHaveBeenCalledWith(
      expect.objectContaining({
        type: 'delete',
        sources: [src],
        permanentDeleteConfirmed: true,
      }),
      undefined,
    );
  });

  it('does not submit a cancelled permanent delete and skips the prompt when disabled', async () => {
    const confirm = vi.fn().mockResolvedValue(false);
    const guarded = withPermanentDeleteConfirmation(controller, confirm);
    await expect(guarded.delete([src], false, false)).resolves.toBeUndefined();
    expect(client.startOperation).not.toHaveBeenCalled();

    await guarded.delete([src2], true, false);
    expect(confirm).toHaveBeenCalledOnce();
    expect(client.startOperation).toHaveBeenCalledOnce();
  });
});
