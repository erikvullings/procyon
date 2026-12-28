import type {
  Location,
  SettingsBackup,
  SettingsImportChoice,
  SettingsSection,
  SettingsSectionPreview,
} from '../../models';

/** Moving settings between computers and back in time (task 0525). */
export interface SettingsBundleClient {
  /** Writes a bundle without secrets into `folder` and returns the new file. */
  exportSettings(sections: readonly SettingsSection[], folder: Location): Promise<Location>;
  previewSettingsImport(file: Location): Promise<SettingsSectionPreview[]>;
  importSettings(file: Location, choices: readonly SettingsImportChoice[]): Promise<void>;
  listSettingsBackups(): Promise<SettingsBackup[]>;
  restoreSettingsBackup(id: string): Promise<void>;
}
