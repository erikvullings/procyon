import m from 'mithril';
import { afterEach, describe, expect, it } from 'vitest';

import { createToolsController, type ToolsClient } from './tools-controller';
import { ToolsView } from './tools-view';

describe('Toolbox view', () => {
  const root = document.createElement('div');

  afterEach(() => m.mount(root, null));

  it('chooses the tool from the breadcrumb', () => {
    const controller = createToolsController({
      client: {} as ToolsClient,
      folder: { providerId: 'local', uri: 'file:///work' },
      redraw: () => {},
    });
    m.mount(root, { view: () => m(ToolsView, { controller, notify: () => {} }) });
    const picker = root.querySelector<HTMLSelectElement>('nav, [role="navigation"] select');

    expect(picker?.value).toBe('clipboard');
    if (picker === null) return;
    picker.value = 'base64';
    picker.dispatchEvent(new Event('change'));

    expect(controller.state.tool).toBe('base64');
    expect(root.querySelector('.fm-tools-list')).toBeNull();
  });
});
