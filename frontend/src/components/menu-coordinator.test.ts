import { afterEach, describe, expect, it, vi } from 'vitest';
import { closeAllMenus, installModalMenuCloser, registerMenus } from './menu-coordinator';

describe('menu coordinator', () => {
  const stops: Array<() => void> = [];
  afterEach(() => {
    for (const stop of stops.splice(0)) stop();
    document.body.replaceChildren();
  });

  it('closes every menu group except the one about to open a menu', () => {
    const favourites = {};
    const workspaces = {};
    const closeFavourites = vi.fn();
    const closeWorkspaces = vi.fn();
    stops.push(
      registerMenus(favourites, closeFavourites),
      registerMenus(workspaces, closeWorkspaces),
    );

    closeAllMenus(favourites);
    expect(closeFavourites).not.toHaveBeenCalled();
    expect(closeWorkspaces).toHaveBeenCalledOnce();

    closeAllMenus();
    expect(closeFavourites).toHaveBeenCalledOnce();
    expect(closeWorkspaces).toHaveBeenCalledTimes(2);
  });

  it('forgets a group once it unregisters', () => {
    const close = vi.fn();
    const unregister = registerMenus({}, close);
    unregister();
    closeAllMenus();
    expect(close).not.toHaveBeenCalled();
  });

  it('closes the menus when a dialog opens, not when one is already open or closes', async () => {
    const close = vi.fn();
    stops.push(registerMenus({}, close), installModalMenuCloser());

    const modal = document.createElement('div');
    modal.className = 'modal';
    document.body.append(modal);
    await Promise.resolve();
    expect(close).not.toHaveBeenCalled();

    modal.className = 'modal active';
    await vi.waitFor(() => expect(close).toHaveBeenCalledOnce());

    modal.className = 'modal';
    await Promise.resolve();
    await Promise.resolve();
    expect(close).toHaveBeenCalledOnce();
  });
});
