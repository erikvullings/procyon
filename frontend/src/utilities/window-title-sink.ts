import type { WindowHostClient } from '../api/client/window-host-client.ts';

/** Applies a title to the host window; implementations never throw. */
export type WindowTitleSink = (title: string) => void;

/** Routes titles through the runtime's window host (native title on desktop, `document.title` elsewhere). */
export function createWindowTitleSink(
  host: Pick<WindowHostClient, 'setWindowTitle'>,
): WindowTitleSink {
  return (title) => {
    void host.setWindowTitle(title).catch(() => undefined);
  };
}

/** Wraps a sink so it only fires when the title actually changed. */
export function dedupeWindowTitleSink(sink: WindowTitleSink): WindowTitleSink {
  let last: string | undefined;
  return (title) => {
    if (title === last) return;
    last = title;
    sink(title);
  };
}
