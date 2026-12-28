import type { CertificateDto } from '../api/generated/models/certificateDto';
import type { CertificateFileDto } from '../api/generated/models/certificateFileDto';
import type { ExecutableArchitectureDto } from '../api/generated/models/executableArchitectureDto';
import type { ExecutableInfoDto } from '../api/generated/models/executableInfoDto';
import type { FontInfoDto } from '../api/generated/models/fontInfoDto';
import type { MailPreviewDto } from '../api/generated/models/mailPreviewDto';

/** The names and character coverage of a font file (task 0520). */
export type FontInfo = FontInfoDto;

/** The public facts of one certificate. */
export type Certificate = CertificateDto;

/** The certificates of a file; private keys are never included. */
export type CertificateFile = CertificateFileDto;

/** Headers, body and attachment list of an e-mail file. */
export type MailPreview = MailPreviewDto;

/** One architecture's image of a binary. */
export type ExecutableArchitecture = ExecutableArchitectureDto;

/** What an executable or application package is. */
export type ExecutableInfo = ExecutableInfoDto;
