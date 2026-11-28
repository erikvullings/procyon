import { describe, expect, it } from 'vitest';
import { DEFAULT_TOOLBAR_LAYOUT, type ToolbarLayout } from '../../models/toolbar-layout';
import { toolbarLayoutFromDto, toolbarLayoutToDto } from './toolbar-layout-mapping';

describe('toolbar layout wire mapping', () => {
  it('round-trips every item kind and label mode unchanged', () => {
    const layout: ToolbarLayout = DEFAULT_TOOLBAR_LAYOUT;
    expect(toolbarLayoutFromDto(toolbarLayoutToDto(layout))).toEqual(layout);
  });

  it('round-trips the overflow marker and sidebar entries', () => {
    const layout: ToolbarLayout = {
      version: 1,
      items: [{ kind: 'overflow' }, { kind: 'action', actionId: 'core.copy', labels: 'icon' }],
      sidebar: [{ kind: 'action', actionId: 'core.copyPath' }],
    };
    expect(toolbarLayoutFromDto(toolbarLayoutToDto(layout))).toEqual(layout);
  });

  it('maps separators to the wire form without an action id', () => {
    expect(toolbarLayoutToDto({ version: 1, items: [{ kind: 'separator' }], sidebar: [] })).toEqual(
      {
        items: [{ kind: 'separator' }],
        sidebar: [],
      },
    );
  });

  it('drops wire entries the model rejects rather than failing the whole layout', () => {
    const layout = toolbarLayoutFromDto({
      items: [
        { kind: 'action', actionId: 'core.copy', labels: 'icon' },
        { kind: 'action', actionId: 'core.copy', labels: 'icon-text' },
      ],
      sidebar: [],
    });
    expect(layout.items).toEqual([{ kind: 'action', actionId: 'core.copy', labels: 'icon' }]);
  });
});
