/**
 * The app's screen-reader announcements (task 0530): one polite and one assertive live region,
 * written to directly so that announcing never needs a redraw or a slot in the state tree.
 */
import m, { type Component } from 'mithril';

import { t } from '../i18n';
import './live-announcer.css';

export interface AnnounceOptions {
  /** Interrupts what the screen reader is saying; only for failures. */
  readonly assertive?: boolean;
  /** Is said first and never folded into "n more updates", e.g. a request for a decision. */
  readonly priority?: boolean;
}

interface Message {
  readonly text: string;
  readonly priority: boolean;
}

/** Messages arriving this close together are read as one. */
const GATHER_MS = 100;
/** Shortest time between two writes to the same region. */
const MIN_INTERVAL_MS = 1_000;
const MAX_JOINED = 3;

class Channel {
  private element: HTMLElement | undefined;
  private queue: Message[] = [];
  private timer: ReturnType<typeof setTimeout> | undefined;
  private lastWrite = Number.NEGATIVE_INFINITY;
  private repeat = false;

  attach(element: HTMLElement | undefined): void {
    this.element = element;
  }

  push(message: Message): void {
    this.queue.push(message);
    this.schedule();
  }

  reset(): void {
    if (this.timer !== undefined) clearTimeout(this.timer);
    this.timer = undefined;
    this.queue = [];
    this.lastWrite = Number.NEGATIVE_INFINITY;
    this.repeat = false;
  }

  private schedule(): void {
    if (this.timer !== undefined) return;
    const wait = Math.max(GATHER_MS, this.lastWrite + MIN_INTERVAL_MS - Date.now());
    this.timer = setTimeout(() => this.flush(), wait);
  }

  private flush(): void {
    this.timer = undefined;
    const messages = this.queue.splice(0);
    const first = messages.filter((message) => message.priority);
    const others = messages.filter((message) => !message.priority);
    const room = Math.max(0, MAX_JOINED - first.length);
    const left = others.length - room;
    const joined = [...first, ...others.slice(0, room)].map((message) => message.text);
    if (left > 0) joined.push(t('a11y', 'moreUpdates', left));
    if (this.element === undefined || joined.length === 0) return;
    // A trailing no-break space makes a repeated message a change, so it is read again.
    this.repeat = !this.repeat;
    this.element.textContent = `${joined.join('. ')}${this.repeat ? '' : '\u00a0'}`;
    this.lastWrite = Date.now();
  }
}

const polite = new Channel();
const assertive = new Channel();

export function announce(text: string, options: AnnounceOptions = {}): void {
  const channel = options.assertive === true ? assertive : polite;
  channel.push({ text, priority: options.priority === true });
}

/** Drops pending messages; for tests. */
export function resetAnnouncer(): void {
  polite.reset();
  assertive.reset();
}

function region(channel: Channel, role: 'status' | 'alert', live: 'polite' | 'assertive') {
  return m('.fm-live-region', {
    role,
    'aria-live': live,
    'aria-atomic': 'true',
    oncreate: ({ dom }: m.VnodeDOM) => channel.attach(dom as HTMLElement),
    onremove: () => channel.attach(undefined),
  });
}

/** Mounted once, by the app shell. The regions must exist before anything is written to them. */
export const LiveAnnouncer: Component = {
  view: () => [region(polite, 'status', 'polite'), region(assertive, 'alert', 'assertive')],
};
