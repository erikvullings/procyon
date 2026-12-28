import {
  type EntrySummary,
  type Location,
  SETTINGS_SECTIONS,
  type SettingsImportChoice,
  type SettingsImportMode,
  type SettingsSection,
} from '../../models';

/** Opens "Export and import settings…" (task 0525). */
export const SETTINGS_TRANSFER_ACTION_ID = 'client.settingsTransfer';

/** The bundle to import: exactly one selected zip file. */
export function bundleFile(
  entries: readonly Pick<EntrySummary, 'kind' | 'name' | 'location'>[],
): Location | undefined {
  const [only, ...rest] = entries;
  return rest.length === 0 && only?.kind === 'file' && only.name.toLowerCase().endsWith('.zip')
    ? only.location
    : undefined;
}

export type SectionDecision = SettingsImportMode | 'skip';

export function importChoices(
  decisions: Partial<Record<SettingsSection, SectionDecision>>,
): SettingsImportChoice[] {
  return SETTINGS_SECTIONS.flatMap((section) => {
    const mode = decisions[section];
    return mode === undefined || mode === 'skip' ? [] : [{ section, mode }];
  });
}
