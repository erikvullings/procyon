/**
 * The theme currently painted. CSS follows the custom properties on its own; anything that keeps
 * its own copy of colours or metrics (CodeMirror, xterm) subscribes here.
 */
import { THEMES, type ThemeDefinition } from './theme-registry';

type Listener = (theme: ThemeDefinition) => void;

let current: ThemeDefinition = THEMES.light;
const listeners = new Set<Listener>();

export function activeTheme(): ThemeDefinition {
  return current;
}

/** Called after the tokens are written, also when only a font or row metric changed. */
export function publishActiveTheme(theme: ThemeDefinition): void {
  current = theme;
  for (const listener of listeners) listener(theme);
}

export function subscribeActiveTheme(listener: Listener): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}
