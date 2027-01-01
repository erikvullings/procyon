/** What the "Convert to favicon" dialog does (task 0569). */
import type { WorkspaceClient } from '../../api/client/workspace-client';
import type { FaviconConflict, Location } from '../../models';

export const FAVICON_ACTION_ID = 'client.favicon';

/** Whether icons can be drawn from `name`. */
export function isFaviconSource(name: string): boolean {
  return /\.(svg|png|jpe?g|webp|gif)$/iu.test(name);
}

export interface FaviconRequest {
  readonly source: Location;
  readonly name: string;
  /** Where the `favicon/` folder goes. */
  readonly folder: Location;
}

export type FaviconStatus =
  | { readonly kind: 'form' }
  | { readonly kind: 'working' }
  /** A `favicon` folder is there already: the person chooses. */
  | { readonly kind: 'exists' }
  | { readonly kind: 'failed'; readonly message: string }
  | { readonly kind: 'done'; readonly folder: Location; readonly html: string };

export type FaviconClient = Pick<WorkspaceClient, 'createFavicon'>;

export function createFaviconController(
  client: FaviconClient,
  request: FaviconRequest,
  redraw: () => void,
  /** Told when files were written, so the folder can be listed again. */
  onWritten: () => void,
) {
  const state: { appName: string; status: FaviconStatus } = {
    appName: '',
    status: { kind: 'form' },
  };

  async function run(conflict?: FaviconConflict): Promise<void> {
    if (state.status.kind === 'working') return;
    state.status = { kind: 'working' };
    redraw();
    try {
      const appName = state.appName.trim();
      const result = await client.createFavicon({
        source: request.source,
        folder: request.folder,
        ...(appName === '' ? {} : { appName }),
        ...(conflict === undefined ? {} : { conflict }),
      });
      state.status = { kind: 'done', folder: result.folder, html: result.html };
      onWritten();
    } catch (error) {
      // Some files may have been written before it failed.
      onWritten();
      const code = (error as { code?: unknown } | undefined)?.code;
      state.status =
        code === 'destinationAlreadyExists'
          ? { kind: 'exists' }
          : { kind: 'failed', message: error instanceof Error ? error.message : String(error) };
    }
    redraw();
  }

  return { state, request, run };
}

export type FaviconController = ReturnType<typeof createFaviconController>;
