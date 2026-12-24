import type { VaultCustomDraftDto } from '../api/generated/models/vaultCustomDraftDto';
import type { VaultFieldDto } from '../api/generated/models/vaultFieldDto';
import type { VaultImportEntryDto } from '../api/generated/models/vaultImportEntryDto';
import type { VaultImportPreviewDto } from '../api/generated/models/vaultImportPreviewDto';
import type { VaultImportRejectedDto } from '../api/generated/models/vaultImportRejectedDto';
import type { VaultItemDto } from '../api/generated/models/vaultItemDto';
import type { VaultItemSummaryDto } from '../api/generated/models/vaultItemSummaryDto';
import type { VaultItemTypeDto } from '../api/generated/models/vaultItemTypeDto';
import type { VaultPasswordOptionsDto } from '../api/generated/models/vaultPasswordOptionsDto';
import type { VaultSaveItemRequestDto } from '../api/generated/models/vaultSaveItemRequestDto';
import type { VaultSecretTargetDto } from '../api/generated/models/vaultSecretTargetDto';
import type { VaultStatusDto } from '../api/generated/models/vaultStatusDto';
import type { VaultTotpCodeDto } from '../api/generated/models/vaultTotpCodeDto';

/** The vault (task 0555). Items and details never carry secrets. */
export type VaultStatus = VaultStatusDto;
export type VaultItemType = VaultItemTypeDto;
export type VaultItemSummary = VaultItemSummaryDto;
export type VaultItem = VaultItemDto;
export type VaultField = VaultFieldDto;
export type VaultItemDraft = VaultSaveItemRequestDto;
export type VaultCustomDraft = VaultCustomDraftDto;
export type VaultSecretTarget = VaultSecretTargetDto;
export type VaultTotpCode = VaultTotpCodeDto;
export type VaultPasswordOptions = VaultPasswordOptionsDto;
export type VaultImportPreview = VaultImportPreviewDto;
export type VaultImportEntry = VaultImportEntryDto;
export type VaultImportRejected = VaultImportRejectedDto;
