import { ThemeManager } from 'mithril-materialized';
import { applyThemeDefinition, THEMES } from './theme-registry';

/**
 * Applies the theme the user currently sees: the explicit choice, or the system preference for
 * `auto`. Call after every `ThemeManager.setTheme` and whenever the system preference changes.
 */
export function applyActiveTheme(): void {
  applyThemeDefinition(THEMES[ThemeManager.getEffectiveTheme()]);
}
