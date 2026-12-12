import type { SemanticClient } from '../../api/client/semantic-client';
import type { Location, WorkspaceId } from '../../models';

export type PhotoEnrolmentClient = Pick<
  SemanticClient,
  'getSemanticFolderStatus' | 'previewSemanticEnrolment' | 'confirmSemanticEnrolment'
>;

/**
 * Makes sure the semantic index includes `folder`, so annotating it needs no separate step.
 * Choosing "Annotate photos in this folder" is the person's consent for that folder. A folder they
 * excluded stays excluded: that is reported, not overridden.
 */
export async function ensureFolderIndexed(
  client: PhotoEnrolmentClient,
  workspaceId: WorkspaceId,
  folder: Location,
): Promise<void> {
  const status = await client.getSemanticFolderStatus({ workspaceId, location: folder });
  if (status.consent === 'includedHere' || status.consent === 'inheritedFromParent') return;
  if (status.consent === 'excluded') {
    throw new Error(status.unavailableReason ?? 'This folder is excluded from the semantic index.');
  }
  const preview = await client.previewSemanticEnrolment({
    workspaceId,
    location: folder,
    recursive: true,
    pdfImagesEnabled: false,
    pdfImagePageBudget: null,
  });
  await client.confirmSemanticEnrolment({
    confirmationId: preview.confirmationId,
    policyRevision: preview.policyRevision,
    workspaceId,
    location: folder,
  });
}
