import type { CertificateDto } from '../api/generated/models/certificateDto';
import type { CertificateFileDto } from '../api/generated/models/certificateFileDto';
import type { FontInfoDto } from '../api/generated/models/fontInfoDto';

/** The names and character coverage of a font file (task 0520). */
export type FontInfo = FontInfoDto;

/** The public facts of one certificate. */
export type Certificate = CertificateDto;

/** The certificates of a file; private keys are never included. */
export type CertificateFile = CertificateFileDto;
