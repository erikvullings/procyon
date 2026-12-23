import { t } from '../../i18n';

const TYPE_KEYS = {
  computer: 'typeComputer',
  website: 'typeWebsite',
  totp: 'typeTotp',
  note: 'typeNote',
  wifi: 'typeWifi',
  apiKey: 'typeApiKey',
  sshKey: 'typeSshKey',
  license: 'typeLicense',
  card: 'typeCard',
  identity: 'typeIdentity',
} as const;

const FIELD_KEYS = {
  host: 'fieldHost',
  username: 'fieldUsername',
  password: 'fieldPassword',
  protocol: 'fieldProtocol',
  urls: 'fieldUrls',
  ssid: 'fieldSsid',
  service: 'fieldService',
  key: 'fieldKey',
  expires: 'fieldExpires',
  privateKey: 'fieldPrivateKey',
  passphrase: 'fieldPassphrase',
  software: 'fieldSoftware',
  holder: 'fieldHolder',
  number: 'fieldNumber',
  cvc: 'fieldCvc',
  pin: 'fieldPin',
  document: 'fieldDocument',
} as const;

/** A type or field a newer version added is shown by its own name. */
export function typeLabel(kind: string): string {
  return Object.hasOwn(TYPE_KEYS, kind)
    ? t('vault', TYPE_KEYS[kind as keyof typeof TYPE_KEYS])
    : kind;
}

export function fieldLabel(name: string): string {
  return Object.hasOwn(FIELD_KEYS, name)
    ? t('vault', FIELD_KEYS[name as keyof typeof FIELD_KEYS])
    : name;
}
