/** An opt-in hook into the operating system (task 0540). */
export type ShellIntegration = 'commandLine' | 'folderMenu' | 'defaultFolderHandler' | 'links';

export interface ShellIntegrationStatus {
  readonly integration: ShellIntegration;
  readonly installed: boolean;
}
