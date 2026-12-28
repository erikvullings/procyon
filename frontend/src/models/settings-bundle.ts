/** Settings export, import and backups (task 0525). */
export const SETTINGS_SECTIONS = [
  'general',
  'themes',
  'keybindings',
  'toolbar',
  'favourites',
  'connections',
  'syncProfiles',
  'renamePresets',
  'templates',
  'agentRules',
  'mcpServers',
  'vocabularies',
  'automation',
] as const;

export type SettingsSection = (typeof SETTINGS_SECTIONS)[number];

export type SettingsImportMode = 'merge' | 'replace';

export interface SettingsSectionPreview {
  section: SettingsSection;
  added: string[];
  changed: string[];
  /** Only here; replacing removes them. */
  removed: string[];
}

export interface SettingsImportChoice {
  section: SettingsSection;
  mode: SettingsImportMode;
}

export interface SettingsBackup {
  id: string;
  createdUnix: number;
}
