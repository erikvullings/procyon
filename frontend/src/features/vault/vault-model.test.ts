import { describe, expect, it } from 'vitest';

import type { VaultItem, VaultItemType } from '../../models';
import { draftFromForm, formFromItem, newForm } from './vault-model';

const WEBSITE: VaultItemType = {
  kind: 'website',
  fields: [
    { name: 'urls', secret: false, multiline: true },
    { name: 'username', secret: false, multiline: false },
    { name: 'password', secret: true, multiline: false },
  ],
};

const STORED: VaultItem = {
  id: 'a',
  kind: 'website',
  title: 'Site',
  tags: ['work', 'web'],
  notes: 'n',
  created: '2026-01-01T00:00:00Z',
  modified: '2026-01-01T00:00:00Z',
  fields: [
    { name: 'urls', secret: false, multiline: true, value: 'https://x.test', isSet: true },
    { name: 'username', secret: false, multiline: false, value: 'ann', isSet: true },
    { name: 'password', secret: true, multiline: false, value: null, isSet: true },
  ],
  custom: [{ name: 'pin', secret: true, multiline: false, value: null, isSet: true }],
  totp: { issuer: 'Site', account: 'ann' },
  recoveryCodesUsed: [false],
};

describe('draftFromForm', () => {
  it('leaves stored secrets alone when an edit does not touch them', () => {
    const draft = draftFromForm(formFromItem(STORED, WEBSITE));

    expect(draft.fields).toEqual({ urls: 'https://x.test', username: 'ann' });
    expect(draft.expectedModified).toBe(STORED.modified);
    expect(draft.custom).toEqual([{ name: 'pin', secret: true, value: null }]);
    expect(draft.totp).toBeNull();
    expect(draft.recoveryCodes).toBeNull();
    expect(draft.tags).toEqual(['work', 'web']);
  });

  it('sends typed secrets, and empty values for what is removed', () => {
    const form = formFromItem(STORED, WEBSITE);
    form.values.password = 'new';
    form.values.username = '';
    form.removeTotp = true;
    form.recoveryCodes = ' one \n\ntwo\n';

    const draft = draftFromForm(form);

    expect(draft.fields).toEqual({ urls: 'https://x.test', username: '', password: 'new' });
    expect(draft.totp).toBe('');
    expect(draft.recoveryCodes).toEqual(['one', 'two']);
  });

  it('clears a stored secret or the recovery codes only when asked', () => {
    const form = formFromItem(STORED, WEBSITE);
    form.cleared.add('password');
    form.removeRecoveryCodes = true;

    const draft = draftFromForm(form);

    expect(draft.fields.password).toBe('');
    expect(draft.recoveryCodes).toEqual([]);
  });

  it('builds a new item with only what was filled in', () => {
    const form = newForm(WEBSITE);
    form.title = 'New';
    form.tags = 'a, b ,';
    form.values.password = 'p';
    form.totp = ' JBSWY3DP ';

    const draft = draftFromForm(form);

    expect(draft).toMatchObject({ id: null, kind: 'website', title: 'New', tags: ['a', 'b'] });
    expect(draft.fields).toEqual({ urls: '', username: '', password: 'p' });
    expect(draft.totp).toBe('JBSWY3DP');
  });
});
