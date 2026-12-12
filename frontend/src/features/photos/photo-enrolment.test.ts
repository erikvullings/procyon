import { describe, expect, it, vi } from 'vitest';
import type { Location } from '../../models';
import { ensureFolderIndexed, type PhotoEnrolmentClient } from './photo-enrolment';

const FOLDER: Location = { providerId: 'mock', uri: 'mock:///photos' };
const WORKSPACE = 'ws-1' as never;

function fakeClient(consent: string) {
  const client = {
    getSemanticFolderStatus: vi.fn().mockResolvedValue({
      consent,
      sourceAvailable: true,
      workspaceReferenced: false,
    }),
    previewSemanticEnrolment: vi
      .fn()
      .mockResolvedValue({ confirmationId: 'c-1', policyRevision: 7 }),
    confirmSemanticEnrolment: vi.fn().mockResolvedValue(undefined),
  };
  return client as typeof client & PhotoEnrolmentClient;
}

describe('ensureFolderIndexed', () => {
  it('enrols a folder that is not indexed yet, without a separate prompt', async () => {
    const client = fakeClient('notIncluded');
    await ensureFolderIndexed(client, WORKSPACE, FOLDER);
    expect(client.previewSemanticEnrolment).toHaveBeenCalledWith(
      expect.objectContaining({ location: FOLDER, recursive: true }),
    );
    expect(client.confirmSemanticEnrolment).toHaveBeenCalledWith({
      confirmationId: 'c-1',
      policyRevision: 7,
      workspaceId: WORKSPACE,
      location: FOLDER,
    });
  });

  it('does nothing for a folder that is already included, here or by its parent', async () => {
    for (const consent of ['includedHere', 'inheritedFromParent']) {
      const client = fakeClient(consent);
      await ensureFolderIndexed(client, WORKSPACE, FOLDER);
      expect(client.previewSemanticEnrolment).not.toHaveBeenCalled();
      expect(client.confirmSemanticEnrolment).not.toHaveBeenCalled();
    }
  });

  it('never overrides a folder the person excluded', async () => {
    const client = fakeClient('excluded');
    await expect(ensureFolderIndexed(client, WORKSPACE, FOLDER)).rejects.toThrow();
    expect(client.confirmSemanticEnrolment).not.toHaveBeenCalled();
  });
});
