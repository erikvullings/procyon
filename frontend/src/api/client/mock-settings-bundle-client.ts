import type {
  Location,
  SettingsBackup,
  SettingsSection,
  SettingsSectionPreview,
} from '../../models';
import type { SettingsBundleClient } from './settings-bundle-client';

/** Enough to try the dialog; nothing is written. */
export class MockSettingsBundleClient implements SettingsBundleClient {
  exportSettings(_sections: readonly SettingsSection[], folder: Location): Promise<Location> {
    return Promise.resolve({
      ...folder,
      uri: `${folder.uri.replace(/\/$/, '')}/procyon-settings.zip`,
    });
  }

  previewSettingsImport(_file: Location): Promise<SettingsSectionPreview[]> {
    return Promise.resolve([
      { section: 'favourites', added: ['favouriteLocations: work'], changed: [], removed: [] },
    ]);
  }

  importSettings(): Promise<void> {
    return Promise.resolve();
  }

  listSettingsBackups(): Promise<SettingsBackup[]> {
    return Promise.resolve([{ id: 'settings-1800000000.zip', createdUnix: 1_800_000_000 }]);
  }

  restoreSettingsBackup(): Promise<void> {
    return Promise.resolve();
  }
}
