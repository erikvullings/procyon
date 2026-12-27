/** How an xterm.js instance is built: its options and the addons it starts with (task 0515). */
import { Unicode11Addon } from '@xterm/addon-unicode11';
import { WebLinksAddon } from '@xterm/addon-web-links';
import { WebglAddon } from '@xterm/addon-webgl';
import type { IDisposable, ITerminalAddon, ITerminalOptions, ITheme, Terminal } from '@xterm/xterm';
import { isSafeExternalUrl } from '../editor/link-actions';

/** Lines kept above the screen when the setting is not known yet. */
export const DEFAULT_SCROLLBACK = 10_000;

/** Opens a link the person clicked in the terminal, if the click asked for it. */
export type TerminalLinkOpener = (event: MouseEvent, uri: string) => void;

/**
 * Opens web links on Cmd+click (Ctrl+click elsewhere), so a plain click stays a click: it places
 * a selection or reaches a program that reads the mouse. Only `http`, `https` and `mailto` open.
 */
export function terminalLinkOpener(mac: boolean, open: (url: string) => void): TerminalLinkOpener {
  return (event, uri) => {
    if ((mac ? event.metaKey : event.ctrlKey) && isSafeExternalUrl(uri)) open(uri);
  };
}

export interface TerminalOptionsInput {
  readonly fontSize: number;
  readonly fontFamily: string;
  readonly theme: ITheme;
  readonly scrollback: number;
  readonly openLink: TerminalLinkOpener;
}

/**
 * The options every terminal starts with. `convertEol` stays off: a PTY sends `\r\n` itself, and
 * full-screen programs rely on a bare line feed keeping the column. Text the app writes into the
 * terminal therefore ends its lines with `\r\n`.
 */
export function terminalOptions(input: TerminalOptionsInput): ITerminalOptions {
  return {
    // Block icons (`registerDecoration`), search highlights and unicode widths are proposed API.
    allowProposedApi: true,
    cursorBlink: true,
    // Lighter than xterm's 400/700, closer to the weight of the panes' proportional text.
    fontWeight: 300,
    fontWeightBold: 500,
    fontSize: input.fontSize,
    ...(input.fontFamily === '' ? {} : { fontFamily: input.fontFamily }),
    theme: input.theme,
    scrollback: input.scrollback,
    // Links a program marks itself (OSC 8) follow the same rule as plain ones.
    linkHandler: { activate: (event, uri) => input.openLink(event, uri) },
  };
}

/** Current emoji and CJK widths, and clickable web addresses. */
export function loadTextAddons(terminal: Terminal, openLink: TerminalLinkOpener): void {
  terminal.loadAddon(new Unicode11Addon());
  terminal.unicode.activeVersion = '11';
  terminal.loadAddon(new WebLinksAddon(openLink));
}

interface RendererAddon extends ITerminalAddon {
  onContextLoss(listener: () => void): IDisposable;
}

/**
 * Draws an opened terminal with WebGL. Without WebGL, or once its context is lost, xterm's DOM
 * renderer draws it instead. Returns whether WebGL is in use.
 */
export function useWebglRenderer(
  terminal: { loadAddon(addon: ITerminalAddon): void },
  create: () => RendererAddon = () => new WebglAddon(),
): boolean {
  let addon: RendererAddon | undefined;
  try {
    addon = create();
    const loaded = addon;
    addon.onContextLoss(() => loaded.dispose());
    terminal.loadAddon(addon);
    return true;
  } catch {
    addon?.dispose();
    return false;
  }
}
