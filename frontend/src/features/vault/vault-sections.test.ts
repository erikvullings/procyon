import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { MockVaultClient } from '../../api/client/mock-vault-client';
import type { VaultItemSummary } from '../../models';
import { itemsInSection, sectionTypes, VAULT_SECTIONS } from './vault-sections';

const root = join(dirname(fileURLToPath(import.meta.url)), '../../../..');
const BACKEND_KINDS = [
  ...readFileSync(join(root, 'crates/fm-vault/src/model.rs'), 'utf8').matchAll(/kind: "(\w+)"/g),
].map((match) => match[1] ?? '');

const item = (kind: string, hasCode = false): VaultItemSummary => ({
  id: kind,
  kind,
  title: kind,
  subtitle: '',
  tags: [],
  hasCode,
});

describe('vault sections', () => {
  it('the mock offers the same item types as the backend', async () => {
    const status = await new MockVaultClient().getVaultStatus();

    expect(status.itemTypes.map((type) => type.kind)).toEqual(BACKEND_KINDS);
  });

  it('puts every item type in exactly one section besides All', () => {
    const grouped = VAULT_SECTIONS.filter((section) => section.id !== 'all').flatMap(
      (section) => section.kinds,
    );

    expect([...grouped].sort()).toEqual([...BACKEND_KINDS].sort());
  });

  it('lists under Codes every item that has a code, and unknown types only under All', () => {
    const items = [item('website', true), item('totp'), item('wifi'), item('future')];
    const ids = (id: 'all' | 'codes' | 'logins') =>
      itemsInSection(id, items).map((found) => found.id);

    expect(ids('codes')).toEqual(['website', 'totp']);
    expect(ids('logins')).toEqual(['website']);
    expect(ids('all')).toEqual(['website', 'totp', 'wifi', 'future']);
  });

  it('offers only the types of the section for a new item', () => {
    const types = BACKEND_KINDS.map((kind) => ({ kind, fields: [] }));

    expect(sectionTypes('keys', types).map((type) => type.kind)).toEqual([
      'apiKey',
      'sshKey',
      'license',
    ]);
    expect(sectionTypes('all', types)).toEqual(types);
  });
});
