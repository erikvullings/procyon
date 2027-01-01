import { describe, expect, it, vi } from 'vitest';

import { createFaviconController, type FaviconClient } from './favicon-controller';

const request = {
  source: { providerId: 'local', uri: 'file:///work/logo.svg' },
  name: 'logo.svg',
  folder: { providerId: 'local', uri: 'file:///work' },
};
const made = {
  folder: { providerId: 'local', uri: 'file:///work/favicon' },
  files: ['favicon.ico'],
  html: '<link>',
};

describe('favicon controller', () => {
  it('asks what to do when the folder exists, then does it', async () => {
    const createFavicon = vi
      .fn<FaviconClient['createFavicon']>()
      .mockRejectedValueOnce(Object.assign(new Error('x'), { code: 'destinationAlreadyExists' }))
      .mockResolvedValueOnce(made);
    const written = vi.fn();
    const controller = createFaviconController({ createFavicon }, request, () => {}, written);
    controller.state.appName = '  My app ';

    await controller.run();
    expect(controller.state.status).toEqual({ kind: 'exists' });

    await controller.run('keepBoth');
    expect(createFavicon).toHaveBeenLastCalledWith({
      source: request.source,
      folder: request.folder,
      appName: 'My app',
      conflict: 'keepBoth',
    });
    expect(controller.state.status).toEqual({ kind: 'done', folder: made.folder, html: '<link>' });
    expect(written).toHaveBeenCalledTimes(2);
  });

  it('shows why nothing was made', async () => {
    const controller = createFaviconController(
      { createFavicon: () => Promise.reject(new Error('not a picture')) },
      request,
      () => {},
      () => {},
    );
    await controller.run();
    expect(controller.state.status).toEqual({ kind: 'failed', message: 'not a picture' });
  });
});
