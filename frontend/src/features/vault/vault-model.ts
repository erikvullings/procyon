import type { VaultItem, VaultItemDraft, VaultItemType } from '../../models';

export interface CustomFieldForm {
  name: string;
  value: string;
  secret: boolean;
  /** A secret with a stored value: left empty it is kept, and its name cannot change. */
  readonly stored: boolean;
}

/** What the item editor holds. Stored secrets are never loaded into it. */
export interface VaultForm {
  readonly id: string | null;
  /** `modified` of the item being edited, so a change made meanwhile is not overwritten. */
  readonly expectedModified: string | null;
  readonly type: VaultItemType;
  title: string;
  tags: string;
  notes: string;
  values: Record<string, string>;
  /** Secret fields that have a stored value. */
  readonly stored: ReadonlySet<string>;
  /** Stored secrets the person wants removed. */
  cleared: Set<string>;
  custom: CustomFieldForm[];
  totp: string;
  readonly hasTotp: boolean;
  removeTotp: boolean;
  recoveryCodes: string;
  readonly recoveryCodeCount: number;
  removeRecoveryCodes: boolean;
}

export function newForm(type: VaultItemType): VaultForm {
  return {
    id: null,
    expectedModified: null,
    type,
    title: '',
    tags: '',
    notes: '',
    values: {},
    stored: new Set(),
    cleared: new Set(),
    custom: [],
    totp: '',
    hasTotp: false,
    removeTotp: false,
    recoveryCodes: '',
    recoveryCodeCount: 0,
    removeRecoveryCodes: false,
  };
}

export function formFromItem(item: VaultItem, type: VaultItemType): VaultForm {
  return {
    ...newForm(type),
    id: item.id,
    expectedModified: item.modified,
    title: item.title,
    tags: item.tags.join(', '),
    notes: item.notes,
    values: Object.fromEntries(
      item.fields.filter((field) => !field.secret).map((field) => [field.name, field.value ?? '']),
    ),
    stored: new Set(
      item.fields.filter((field) => field.secret && field.isSet).map((field) => field.name),
    ),
    custom: item.custom.map((field) => ({
      name: field.name,
      value: field.value ?? '',
      secret: field.secret,
      stored: field.secret && field.isSet,
    })),
    hasTotp: item.totp != null,
    recoveryCodeCount: item.recoveryCodesUsed.length,
  };
}

function lines(text: string, separator: string): string[] {
  return text
    .split(separator)
    .map((part) => part.trim())
    .filter((part) => part !== '');
}

export function draftFromForm(form: VaultForm): VaultItemDraft {
  const fields: Record<string, string> = {};
  for (const spec of form.type.fields) {
    const value = form.values[spec.name] ?? '';
    if (!spec.secret || value !== '') fields[spec.name] = value;
    else if (form.cleared.has(spec.name)) fields[spec.name] = '';
  }
  const totp = form.totp.trim();
  const codes = lines(form.recoveryCodes, '\n');
  return {
    id: form.id,
    expectedModified: form.expectedModified,
    kind: form.type.kind,
    title: form.title,
    tags: lines(form.tags, ','),
    notes: form.notes,
    fields,
    custom: form.custom.map((field) => ({
      name: field.name,
      secret: field.secret,
      value: field.stored && field.value === '' ? null : field.value,
    })),
    totp: totp !== '' ? totp : form.removeTotp ? '' : null,
    recoveryCodes: codes.length > 0 ? codes : form.removeRecoveryCodes ? [] : null,
  };
}
