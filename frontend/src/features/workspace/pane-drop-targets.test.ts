import { describe, expect, it, vi } from 'vitest';

import type { EntrySummary, Location, TabId } from '../../models';
import { createPaneDropTargets, type PaneDropContext } from './pane-drop-targets';

const location = (path: string): Location => ({ providerId: 'mock', uri: `mock:///${path}` });
const folder = (name: string) =>
  ({ id: name, name, kind: 'directory', location: location(`here/${name}`) }) as EntrySummary;
const file = { id: 'f', kind: 'file', location: location('here/f') } as EntrySummary;

function context(overrides: Partial<PaneDropContext> = {}) {
  let activeTab = 'tab-1' as TabId;
  return {
    paneId: 'left' as PaneDropContext['paneId'],
    tab: { id: 'tab-1' as TabId, location: location('here') },
    tabLocation: () => location('other'),
    tabWritable: () => true,
    activeTabId: () => activeTab,
    selectTab: vi.fn((tabId: TabId) => {
      activeTab = tabId;
    }),
    navigate: vi.fn(async () => undefined),
    pathLocation: (path: string) => location(path.slice(1)),
    draggedLocations: () => [location('here/dragged')],
    writable: () => true,
    locationDrop: { over: vi.fn(() => true), drop: vi.fn() },
    ...overrides,
  };
}

describe('createPaneDropTargets', () => {
  it('opens a hovered folder row and goes back to the folder shown before', async () => {
    const deps = context();
    const spring = createPaneDropTargets(deps).entrySpring(folder('sub'));
    const restore = spring?.open();
    expect(deps.navigate).toHaveBeenLastCalledWith(location('here/sub'));
    await restore?.();
    expect(deps.navigate).toHaveBeenLastCalledWith(location('here'));
    expect(deps.selectTab).not.toHaveBeenCalled();
  });

  it('returns to the tab it navigated in before restoring its folder', async () => {
    const deps = context();
    const restore = createPaneDropTargets(deps).entrySpring(folder('sub'))?.open();
    deps.selectTab('tab-2' as TabId);
    await restore?.();
    expect(deps.selectTab).toHaveBeenLastCalledWith('tab-1');
  });

  it('does not spring a file or a folder being dragged', () => {
    const targets = createPaneDropTargets(context());
    expect(targets.entrySpring(file)).toBeUndefined();
    expect(targets.entrySpring(undefined)).toBeUndefined();
    expect(targets.entrySpring(folder('dragged'))).toBeUndefined();
  });

  it('selects a hovered tab and reselects the previous one', async () => {
    const deps = context();
    const targets = createPaneDropTargets(deps);
    expect(targets.tabSpring('tab-1' as TabId)).toBeUndefined();
    const restore = targets.tabSpring('tab-2' as TabId)?.open();
    expect(deps.selectTab).toHaveBeenLastCalledWith('tab-2');
    await restore?.();
    expect(deps.selectTab).toHaveBeenLastCalledWith('tab-1');
  });

  it('gives breadcrumbs and tabs the same drop rules as rows', () => {
    const deps = context({ writable: () => false, tabWritable: () => false });
    const targets = createPaneDropTargets(deps);
    const event = { altKey: false, ctrlKey: false, metaKey: false };
    targets.over(location('a'), event);
    expect(deps.locationDrop.over).toHaveBeenLastCalledWith(location('a'), false, event);
    targets.tabDrop('tab-2' as TabId, event);
    expect(deps.locationDrop.drop).toHaveBeenLastCalledWith(location('other'), false, event);
  });

  it('springs a breadcrumb other than the folder shown', () => {
    const targets = createPaneDropTargets(context());
    expect(targets.locationSpring(location('here'))).toBeUndefined();
    expect(targets.locationSpring(location('up'))).toBeDefined();
  });
});
