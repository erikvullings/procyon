import { describe, expect, it } from 'vitest';

import type { ActionDescriptor, EntryId, EntrySummary } from '../../models';
import {
  availableActions,
  type CommandAvailabilityContext,
  evaluateActionAvailability,
  menuActionsForContext,
} from './availability';

function action(
  id: string,
  requirements: ActionDescriptor['contextRequirements'] = {},
): ActionDescriptor {
  return {
    id,
    title: id,
    category: 'test',
    defaultShortcuts: [],
    contextRequirements: requirements,
    source: { kind: 'core' },
  };
}

function entry(kind: EntrySummary['kind'], readOnly = false): EntrySummary {
  return {
    id: `${kind}-${readOnly}` as EntryId,
    location: { providerId: 'file', uri: `mock:///${kind}` },
    name: kind,
    kind,
    hidden: false,
    readOnly,
    metadataRevision: 1,
  };
}

function archiveEntry(name = 'notes.zip'): EntrySummary {
  return {
    id: `archive-${name}` as EntryId,
    location: { providerId: 'local', uri: `file:///${name}` },
    name,
    kind: 'file',
    hidden: false,
    readOnly: false,
    metadataRevision: 1,
  };
}

function parentEntry(): EntrySummary {
  return {
    id: 'fm:parent:/workspace/project' as EntryId,
    location: { providerId: 'local', uri: '/workspace/project' },
    name: '..',
    kind: 'directory',
    hidden: false,
    readOnly: true,
    metadataRevision: 0,
  };
}

function context(overrides: Partial<CommandAvailabilityContext> = {}): CommandAvailabilityContext {
  return {
    selectedEntries: [],
    locationWritable: true,
    clipboardHasEntries: false,
    openTerminalSupported: false,
    ...overrides,
  };
}

describe('command availability', () => {
  it('gates SPA actions by the cursor extension rather than marked selections', () => {
    const descriptor = action('procyon.svgo.open', { requiresSingleSelection: true });
    const plugins = [
      {
        id: 'procyon.svgo',
        name: 'SVGO',
        version: '1',
        description: '',
        enabled: true,
        spaPanel: { actionId: descriptor.id, extensions: ['svg'] },
      },
    ];
    const svg = { ...archiveEntry('diagram.SVG'), name: 'diagram.SVG' };
    expect(
      evaluateActionAvailability(
        descriptor,
        context({
          selectedEntries: [entry('directory'), entry('file')],
          cursorEntry: svg,
          plugins,
        }),
      ).available,
    ).toBe(true);
    const remote = {
      ...svg,
      location: { providerId: 'sftp', uri: 'sftp://host/diagram.SVG' },
    };
    expect(
      evaluateActionAvailability(descriptor, context({ cursorEntry: remote, plugins })),
    ).toMatchObject({ available: false, reason: 'SVGO can edit only local SVG files' });
    expect(
      evaluateActionAvailability(
        descriptor,
        context({
          cursorEntry: remote,
          plugins: plugins.map((plugin) => ({ ...plugin, id: 'other.panel' })),
        }),
      ).available,
    ).toBe(true);
    expect(
      evaluateActionAvailability(
        descriptor,
        context({ selectedEntries: [svg], cursorEntry: archiveEntry('notes.txt'), plugins }),
      ).available,
    ).toBe(false);
    expect(
      evaluateActionAvailability(
        descriptor,
        context({
          cursorEntry: svg,
          plugins: plugins.map((plugin) => ({ ...plugin, enabled: false })),
        }),
      ).available,
    ).toBe(false);
    expect(
      evaluateActionAvailability(
        descriptor,
        context({
          cursorEntry: archiveEntry('notes.txt'),
          plugins: plugins.map((plugin) => ({
            ...plugin,
            spaPanel: { actionId: descriptor.id, extensions: [] },
          })),
        }),
      ).available,
    ).toBe(true);
    expect(
      evaluateActionAvailability(
        { ...descriptor, contextRequirements: { featureAvailable: false } },
        context({ cursorEntry: svg, plugins }),
      ).available,
    ).toBe(false);
  });

  it('evaluates registry requirements without mutating the action or context', () => {
    const descriptor = action('core.rename', { requiresSingleSelection: true });
    const input = context();

    expect(evaluateActionAvailability(descriptor, input)).toEqual({
      action: descriptor,
      available: false,
      reason: 'Select exactly one item',
    });
    expect(descriptor.contextRequirements).toEqual({ requiresSingleSelection: true });
    expect(input.selectedEntries).toEqual([]);
  });

  it('adapts entry actions for a file, directory, multiple selection, and read-only entries', () => {
    const actions = [
      action('core.open', { requiresSingleSelection: true }),
      action('core.rename', { requiresSingleSelection: true }),
      action('core.copy', { requiresSelection: true }),
      action('core.move', { requiresSelection: true }),
      action('core.delete', { requiresSelection: true }),
    ];

    expect(availableActions(actions, context({ selectedEntries: [entry('file')] }))).toEqual([
      { action: actions[0], available: true },
      { action: actions[1], available: true },
      { action: actions[2], available: true },
      { action: actions[3], available: true },
      { action: actions[4], available: true },
    ]);
    expect(availableActions(actions, context({ selectedEntries: [entry('directory')] }))).toEqual(
      expect.arrayContaining([{ action: actions[0], available: true }]),
    );
    expect(
      availableActions(actions, context({ selectedEntries: [entry('file'), entry('directory')] })),
    ).toEqual(
      expect.arrayContaining([
        { action: actions[0], available: false, reason: 'Select exactly one item' },
        { action: actions[1], available: false, reason: 'Select exactly one item' },
      ]),
    );
    expect(availableActions(actions, context({ selectedEntries: [entry('file', true)] }))).toEqual(
      expect.arrayContaining([
        { action: actions[1], available: false, reason: 'Selected item is read-only' },
        { action: actions[3], available: false, reason: 'Selected item is read-only' },
        { action: actions[4], available: false, reason: 'Selected item is read-only' },
      ]),
    );
  });

  it('composes empty-area location actions from the registry and disables unavailable targets', () => {
    const actions = [
      action('core.createDirectory'),
      action('core.newFromTemplate'),
      action('core.paste'),
      action('core.refresh'),
      action('core.openTerminal'),
      action('core.copy', { requiresSelection: true }),
    ];

    expect(menuActionsForContext(actions, context({ locationWritable: false }))).toEqual([
      { action: actions[0], available: false, reason: 'This location is read-only' },
      { action: actions[1], available: false, reason: 'This location is read-only' },
      { action: actions[2], available: false, reason: 'This location is read-only' },
      { action: actions[3], available: true },
      { action: actions[4], available: false, reason: 'Terminal is not supported by this host' },
    ]);
  });

  it('includes core.revealInSystemFileManager in the selection-context menu (task 0061)', () => {
    const actions = [
      action('core.open', { requiresSingleSelection: true }),
      action('core.revealInSystemFileManager', { requiresSingleSelection: true }),
      action('core.createDirectory'),
    ];

    const menu = menuActionsForContext(actions, context({ selectedEntries: [entry('file')] }));

    // New folder is offered beside a selection too (task 0312), after the open group.
    expect(menu.map((item) => item.action.id)).toEqual([
      'core.open',
      'core.revealInSystemFileManager',
      'core.createDirectory',
    ]);
    expect(menu).toEqual([
      { action: actions[0], available: true },
      { action: actions[1], available: true },
      { action: actions[2], available: true },
    ]);
  });

  it('includes core.view and core.edit in the selection-context menu (tasks 0087/0086)', () => {
    const actions = [
      action('core.open', { requiresSingleSelection: true }),
      action('core.view', { requiresSingleSelection: true }),
      action('core.edit', { requiresSingleSelection: true }),
      action('core.createDirectory'),
    ];

    const menu = menuActionsForContext(actions, context({ selectedEntries: [entry('file')] }));

    expect(menu.map((item) => item.action.id)).toEqual([
      'core.open',
      'core.view',
      'core.edit',
      'core.createDirectory',
    ]);
    expect(menu).toEqual([
      { action: actions[0], available: true },
      { action: actions[1], available: true },
      { action: actions[2], available: true },
      { action: actions[3], available: true },
    ]);
  });

  it('offers Quick Look only for one local file', () => {
    const quickLook = action('core.quickLook', {
      featureAvailable: true,
      requiresSingleSelection: true,
    });
    const localFile = {
      ...entry('file'),
      location: { providerId: 'local', uri: 'file:///tmp/report.pdf' },
    };
    const remoteFile = {
      ...entry('file'),
      location: { providerId: 'sftp', uri: 'sftp://connection/report.pdf' },
    };

    expect(menuActionsForContext([quickLook], context({ selectedEntries: [localFile] }))).toEqual([
      { action: quickLook, available: true },
    ]);
    expect(
      evaluateActionAvailability(quickLook, context({ selectedEntries: [remoteFile] })),
    ).toEqual({
      action: quickLook,
      available: false,
      reason: 'Quick Look is available only for local files',
    });
    expect(
      evaluateActionAvailability(quickLook, context({ selectedEntries: [entry('directory')] })),
    ).toEqual({
      action: quickLook,
      available: false,
      reason: 'Quick Look is available only for local files',
    });
  });

  it('includes the available copy name and path actions in the selection-context menu (task 0093)', () => {
    const actions = [
      action('core.copyRelativePath', { requiresSelection: true }),
      action('core.copyPath', { requiresSelection: true }),
      action('core.rename', { requiresSelection: true }),
      action('core.copyName', { requiresSelection: true }),
    ];

    expect(
      menuActionsForContext(actions, context({ selectedEntries: [entry('file')] })).map(
        (item) => item.action.id,
      ),
    ).toEqual(['core.copyName', 'core.copyPath', 'core.copyRelativePath', 'core.rename']);
  });

  it('offers only full and relative path copying for the synthetic parent row', () => {
    const actions = [
      action('core.open', { requiresSingleSelection: true }),
      action('core.copyName', { requiresSelection: true }),
      action('core.copyPath', { requiresSelection: true }),
      action('core.copyRelativePath', { requiresSelection: true }),
      action('core.rename', { requiresSingleSelection: true }),
    ];

    expect(
      menuActionsForContext(actions, context({ selectedEntries: [parentEntry()] })).map(
        (item) => item.action.id,
      ),
    ).toEqual(['core.copyPath', 'core.copyRelativePath']);
  });

  it('includes core.pack and core.moveToArchive for any selection, single or multiple', () => {
    const actions = [
      action('core.pack', { requiresSelection: true }),
      action('core.moveToArchive', { requiresSelection: true }),
    ];

    expect(
      menuActionsForContext(actions, context({ selectedEntries: [entry('file')] })).map(
        (item) => item.action.id,
      ),
    ).toEqual(['core.pack', 'core.moveToArchive']);
    expect(
      menuActionsForContext(
        actions,
        context({ selectedEntries: [entry('file'), entry('directory')] }),
      ).map((item) => item.action.id),
    ).toEqual(['core.pack', 'core.moveToArchive']);
  });

  it('offers upload and download to this computer only on a browser host (task 0527)', () => {
    const actions = [
      action('core.uploadFiles'),
      action('core.uploadFolder'),
      action('core.downloadToComputer', { requiresSelection: true }),
    ];
    const selected = { selectedEntries: [entry('file')] };

    expect(availableActions(actions, context(selected)).map((item) => item.available)).toEqual([
      false,
      false,
      false,
    ]);
    expect(
      availableActions(actions, context({ ...selected, browserTransferSupported: true })).map(
        (item) => [item.action.id, item.available],
      ),
    ).toEqual([
      ['core.uploadFiles', true],
      ['core.uploadFolder', true],
      ['core.downloadToComputer', true],
    ]);
    // The menu for a selection offers the download, and leaves it out on other hosts.
    expect(
      menuActionsForContext(actions, context({ ...selected, browserTransferSupported: true })).map(
        (item) => item.action.id,
      ),
    ).toContain('core.downloadToComputer');
    expect(
      menuActionsForContext(actions, context(selected)).filter((item) => !item.hidden),
    ).toEqual([]);
  });

  it('offers core.downloadNow only for selections that report cloud availability (task 0164)', () => {
    const download = action('core.downloadNow', { requiresSelection: true });
    const placeholder: EntrySummary = { ...entry('file'), availability: 'onlineOnly' };
    const local: EntrySummary = { ...entry('file', false), availability: 'local' };

    // Left out of the menu where the item is not a cloud placeholder at all.
    expect(
      menuActionsForContext([download], context({ selectedEntries: [entry('file')] })),
    ).toMatchObject([{ action: { id: 'core.downloadNow' }, available: false, hidden: true }]);
    // Enabled for a placeholder, including a mix with local files.
    expect(
      menuActionsForContext([download], context({ selectedEntries: [placeholder, local] })).map(
        (item) => item.action.id,
      ),
    ).toEqual(['core.downloadNow']);
    // Left out too when every reported file is already local: nothing to download.
    expect(
      evaluateActionAvailability(download, context({ selectedEntries: [local] })),
    ).toMatchObject({ available: false, hidden: true, reason: 'Already on this device' });
  });

  it('offers core.freeLocalSpace only when a selected iCloud file has a local copy to free (task 0164)', () => {
    const free = action('core.freeLocalSpace', { requiresSelection: true });
    const icloud: EntrySummary = { ...entry('file'), availability: 'localEvictable' };
    const cloud: EntrySummary = { ...entry('file', false), availability: 'onlineOnly' };

    expect(evaluateActionAvailability(free, context({ selectedEntries: [icloud] }))).toMatchObject({
      available: true,
    });
    expect(evaluateActionAvailability(free, context({ selectedEntries: [cloud] }))).toMatchObject({
      available: false,
      hidden: true,
      reason: 'Only cloud files with a local copy can free space',
    });
    expect(
      menuActionsForContext([free], context({ selectedEntries: [entry('file')] })),
    ).toMatchObject([{ action: { id: 'core.freeLocalSpace' }, available: false, hidden: true }]);
  });

  it('offers core.keepDownloaded only for OneDrive files, with a reason for other cloud files (task 0164)', () => {
    const keep = action('core.keepDownloaded', { requiresSelection: true });
    const oneDrive: EntrySummary = {
      ...entry('file'),
      availability: 'onlineOnly',
      cloudProvider: 'oneDrive',
    };
    const icloud: EntrySummary = {
      ...entry('file', false),
      availability: 'localEvictable',
      cloudProvider: 'iCloud',
    };

    expect(
      evaluateActionAvailability(keep, context({ selectedEntries: [oneDrive] })),
    ).toMatchObject({
      available: true,
    });
    expect(evaluateActionAvailability(keep, context({ selectedEntries: [icloud] }))).toMatchObject({
      available: false,
      reason: 'Only OneDrive files can be kept downloaded',
    });
    expect(
      menuActionsForContext([keep], context({ selectedEntries: [entry('file')] })),
    ).toMatchObject([{ action: { id: 'core.keepDownloaded' }, available: false, hidden: true }]);
  });

  it('counts a placeholder that is already downloading toward downloadNow (task 0164)', () => {
    const download = action('core.downloadNow', { requiresSelection: true });
    const busy: EntrySummary = { ...entry('file'), availability: 'downloading', size: 10 };

    expect(
      evaluateActionAvailability(download, context({ selectedEntries: [busy] })),
    ).toMatchObject({ available: true });
  });

  it('disables core.downloadNow with a reason when the selection is too large to download at once', () => {
    const download = action('core.downloadNow', { requiresSelection: true });
    const big = (name: string): EntrySummary => ({
      ...entry('file'),
      name,
      size: 1_500_000_000,
      availability: 'onlineOnly',
    });

    expect(
      evaluateActionAvailability(
        download,
        context({ selectedEntries: [big('a.bin'), big('b.bin')] }),
      ),
    ).toMatchObject({
      available: false,
      reason: 'Select less than 2 GB of cloud files at a time',
    });
    expect(
      evaluateActionAvailability(download, context({ selectedEntries: [big('a.bin')] })),
    ).toMatchObject({ available: true });
  });

  it('shows core.extract for a single selected archive file, and disables it otherwise', () => {
    const actions = [action('core.extract', { requiresSingleSelection: true })];

    expect(availableActions(actions, context({ selectedEntries: [archiveEntry()] }))).toEqual([
      { action: actions[0], available: true },
    ]);
    expect(availableActions(actions, context({ selectedEntries: [entry('file')] }))).toEqual([
      { action: actions[0], available: false, reason: 'Select an archive file', hidden: true },
    ]);
    expect(
      availableActions(actions, context({ selectedEntries: [archiveEntry(), entry('file')] })),
    ).toEqual([{ action: actions[0], available: false, reason: 'Select exactly one item' }]);
  });

  it('keeps core.trash available for a read-only selection, unlike core.delete (task 0043)', () => {
    const actions = [
      action('core.trash', { requiresSelection: true }),
      action('core.delete', { requiresSelection: true }),
    ];

    const result = availableActions(actions, context({ selectedEntries: [entry('file', true)] }));

    expect(result).toEqual([
      { action: actions[0], available: true },
      { action: actions[1], available: false, reason: 'Selected item is read-only' },
    ]);
  });

  describe('core.uninstallApplication (task 0148)', () => {
    function appBundleEntry(name = 'Widget.app'): EntrySummary {
      return {
        id: `app-${name}` as EntryId,
        location: { providerId: 'local', uri: `file:///Applications/${name}` },
        name,
        kind: 'file',
        hidden: false,
        readOnly: false,
        metadataRevision: 1,
      };
    }

    it('is available for a sole selected .app-suffixed entry', () => {
      const descriptor = action('core.uninstallApplication', { requiresSingleSelection: true });

      expect(
        evaluateActionAvailability(descriptor, context({ selectedEntries: [appBundleEntry()] })),
      ).toEqual({ action: descriptor, available: true });
    });

    it('is unavailable when the sole selected entry is not a .app bundle', () => {
      const descriptor = action('core.uninstallApplication', { requiresSingleSelection: true });

      expect(
        evaluateActionAvailability(descriptor, context({ selectedEntries: [entry('file')] })),
      ).toEqual({
        action: descriptor,
        available: false,
        reason: 'Select an application',
        hidden: true,
      });
    });

    it('is unavailable with two or more selected entries even if one is a .app bundle', () => {
      const descriptor = action('core.uninstallApplication', { requiresSingleSelection: true });

      expect(
        evaluateActionAvailability(
          descriptor,
          context({ selectedEntries: [appBundleEntry(), entry('file')] }),
        ),
      ).toEqual({ action: descriptor, available: false, reason: 'Select exactly one item' });
    });
  });

  describe('checksum and duplicate commands (task 0077)', () => {
    it('offers checksum calculation for a file selection', () => {
      const descriptor = action('core.calculateChecksum', { requiresSelection: true });
      expect(
        evaluateActionAvailability(
          descriptor,
          context({ selectedEntries: [entry('file')], checksumSupported: true }),
        ).available,
      ).toBe(true);
    });

    it('gates checksum calculation on the provider CHECKSUM capability', () => {
      const descriptor = action('core.calculateChecksum', { requiresSelection: true });
      expect(
        evaluateActionAvailability(
          descriptor,
          context({ selectedEntries: [entry('file')], checksumSupported: false }),
        ),
      ).toEqual({
        action: descriptor,
        available: false,
        reason: 'This location does not support checksums',
      });
    });

    it('rejects a directory-only selection for checksums', () => {
      const descriptor = action('core.calculateChecksum', { requiresSelection: true });
      expect(
        evaluateActionAvailability(
          descriptor,
          context({ selectedEntries: [entry('directory')], checksumSupported: true }),
        ),
      ).toEqual({
        action: descriptor,
        available: false,
        reason: 'Select one or more files',
      });
    });

    it('gates duplicate detection on the CHECKSUM capability and an open directory', () => {
      const descriptor = action('core.findDuplicates');
      expect(
        evaluateActionAvailability(descriptor, context({ checksumSupported: false })).available,
      ).toBe(false);
      expect(
        evaluateActionAvailability(
          descriptor,
          context({ checksumSupported: true, hasActiveLocation: false }),
        ),
      ).toEqual({
        action: descriptor,
        available: false,
        reason: 'Open a directory first',
      });
      expect(
        evaluateActionAvailability(
          descriptor,
          context({ checksumSupported: true, hasActiveLocation: true }),
        ).available,
      ).toBe(true);
    });

    it('needs no selection to find duplicates', () => {
      const descriptor = action('core.findDuplicates');
      expect(
        evaluateActionAvailability(descriptor, context({ selectedEntries: [] })).available,
      ).toBe(true);
    });
  });
});

describe('media queue actions (task 0263)', () => {
  const play = action('client.play', { requiresSelection: true });
  const song = { ...archiveEntry('song.mp3') };

  it('is available for media files and folders but not for other files', () => {
    expect(evaluateActionAvailability(play, context({ selectedEntries: [song] })).available).toBe(
      true,
    );
    expect(
      evaluateActionAvailability(play, context({ selectedEntries: [entry('directory')] }))
        .available,
    ).toBe(true);
    expect(
      evaluateActionAvailability(play, context({ selectedEntries: [archiveEntry('notes.txt')] }))
        .available,
    ).toBe(false);
  });

  it('appears in the context menu of a selection, right after the open actions', () => {
    const actions = menuActionsForContext(
      [
        action('core.open'),
        action('client.addToQueue'),
        action('client.play'),
        action('core.copy'),
      ],
      context({ selectedEntries: [song] }),
    );
    expect(actions.map((candidate) => candidate.action.id)).toEqual([
      'core.open',
      'client.play',
      'client.addToQueue',
      'core.copy',
    ]);
  });

  it('keeps the recursive variants out of the context menu', () => {
    const actions = menuActionsForContext(
      [action('client.playRecursive')],
      context({ selectedEntries: [song] }),
    );
    expect(actions).toEqual([]);
  });
});

describe('compare files action (task 0256)', () => {
  const compare = action('client.compareFiles', { requiresSelection: true });

  it('is available for one or two selected files', () => {
    for (const selectedEntries of [
      [archiveEntry('a.txt')],
      [archiveEntry('a.txt'), archiveEntry('b.txt')],
    ]) {
      expect(evaluateActionAvailability(compare, context({ selectedEntries })).available).toBe(
        true,
      );
    }
  });

  it('is unavailable for three files or a folder in the selection', () => {
    const three = [archiveEntry('a.txt'), archiveEntry('b.txt'), archiveEntry('c.txt')];
    expect(evaluateActionAvailability(compare, context({ selectedEntries: three })).available).toBe(
      false,
    );
    expect(
      evaluateActionAvailability(
        compare,
        context({ selectedEntries: [archiveEntry('a.txt'), entry('directory')] }),
      ).available,
    ).toBe(false);
  });

  it('is unavailable without a selection', () => {
    expect(evaluateActionAvailability(compare, context({ selectedEntries: [] })).available).toBe(
      false,
    );
  });
});
