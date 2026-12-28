/**
 * The app's one way to show a toast. The library parses what it is given as HTML, and messages
 * carry file names and error text, so everything is escaped here.
 */
import { toast as materialToast, type ToastOptions } from 'mithril-materialized';

export type AppToastOptions = Omit<ToastOptions, 'html'> & {
  /** Shown as plain text. */
  readonly text: string;
};

const ENTITIES: Readonly<Record<string, string>> = {
  '&': '&amp;',
  '<': '&lt;',
  '>': '&gt;',
  '"': '&quot;',
  "'": '&#39;',
};

export function toast({ text, ...options }: AppToastOptions): void {
  materialToast({ ...options, html: text.replace(/[&<>"']/g, (c) => ENTITIES[c] ?? c) });
}
