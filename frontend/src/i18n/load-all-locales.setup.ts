import { loadLocale } from './catalogue-loader';
import { LOCALES } from './types';

// Tests switch locales synchronously, so every catalogue is loaded before any test runs. The app
// itself loads only the locale it uses (task 0490).
await Promise.all(LOCALES.map((locale) => loadLocale(locale)));
