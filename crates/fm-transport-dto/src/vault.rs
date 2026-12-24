//! Transport types for the vault (task 0555). Types that carry a secret or the master password
//! deliberately do not implement `Debug`, so they cannot end up in a log by accident. Item lists
//! and details never carry secrets; one secret is fetched per reveal or copy.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

/// One field of an item type.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VaultFieldSpecDto {
    /// Field key.
    pub name: String,
    /// Hidden until revealed.
    pub secret: bool,
    /// Edited as several lines.
    pub multiline: bool,
}

/// An item type and its fields.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VaultItemTypeDto {
    /// Type key.
    pub kind: String,
    /// Fields in display order.
    pub fields: Vec<VaultFieldSpecDto>,
}

/// Where the vault is and whether it is open.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VaultStatusDto {
    /// The chosen vault file, if any.
    pub path: Option<String>,
    /// Where a new vault would go; `None` when the host guesses no folder (a server).
    pub suggested_path: Option<String>,
    /// The chosen file exists.
    pub exists: bool,
    /// The vault is open.
    pub unlocked: bool,
    /// Minutes without use before the vault locks.
    pub idle_minutes: u32,
    /// The item types this version knows.
    pub item_types: Vec<VaultItemTypeDto>,
}

/// Creates or unlocks a vault.
#[derive(Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VaultOpenRequestDto {
    /// Absolute path of the vault file.
    pub path: String,
    /// The master password.
    pub password: String,
}

/// A path to look for a vault at.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VaultPathRequestDto {
    /// Absolute path of the vault file.
    pub path: String,
}

/// What is at a path.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VaultFileDto {
    /// A file is there, so it can be unlocked rather than created.
    pub exists: bool,
}

/// Changes the auto-lock time.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VaultSettingsRequestDto {
    /// 1 to 240 minutes.
    pub idle_minutes: u32,
}

/// Searches titles, tags, notes and open fields.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VaultSearchRequestDto {
    /// Empty lists everything.
    pub query: String,
}

/// An item in a list.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VaultItemSummaryDto {
    /// Identity.
    pub id: Uuid,
    /// Type key.
    pub kind: String,
    /// Title.
    pub title: String,
    /// Username, address or similar; never a secret.
    pub subtitle: String,
    /// Has an authenticator code or recovery codes.
    pub has_code: bool,
    /// Tags.
    pub tags: Vec<String>,
}

/// Matching items, by title.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VaultItemListDto {
    /// The items.
    pub items: Vec<VaultItemSummaryDto>,
}

/// Names one item.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VaultItemRequestDto {
    /// Identity.
    pub id: Uuid,
}

/// A field of an item as shown.
#[derive(Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VaultFieldDto {
    /// Field key, or the label of a custom field.
    pub name: String,
    /// Hidden until revealed.
    pub secret: bool,
    /// Edited as several lines.
    pub multiline: bool,
    /// The value of an open field; `None` for a secret.
    pub value: Option<String>,
    /// A value is stored.
    pub is_set: bool,
}

/// An authenticator entry without its secret.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VaultTotpDto {
    /// Who issued it.
    pub issuer: String,
    /// The account.
    pub account: String,
}

/// One item, without any secret.
#[derive(Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VaultItemDto {
    /// Identity.
    pub id: Uuid,
    /// Type key.
    pub kind: String,
    /// Title.
    pub title: String,
    /// Tags.
    pub tags: Vec<String>,
    /// Notes (Markdown).
    pub notes: String,
    /// RFC 3339.
    pub created: String,
    /// RFC 3339.
    pub modified: String,
    /// The type's fields.
    pub fields: Vec<VaultFieldDto>,
    /// Fields the person added.
    pub custom: Vec<VaultFieldDto>,
    /// Authenticator entry.
    pub totp: Option<VaultTotpDto>,
    /// For each recovery code, whether it is used.
    pub recovery_codes_used: Vec<bool>,
}

/// A custom field being saved.
#[derive(Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VaultCustomDraftDto {
    /// Label.
    pub name: String,
    /// `None` keeps the stored value.
    pub value: Option<String>,
    /// Hidden until revealed.
    pub secret: bool,
}

/// Adds or changes an item. Stored secrets need not be sent back.
#[derive(Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VaultSaveItemRequestDto {
    /// `None` adds an item.
    pub id: Option<Uuid>,
    /// `modified` of the item as loaded; a later change refuses the edit.
    pub expected_modified: Option<String>,
    /// Type key.
    pub kind: String,
    /// Title.
    pub title: String,
    /// Tags.
    pub tags: Vec<String>,
    /// Notes.
    pub notes: String,
    /// Only the named fields change; an empty value removes one.
    pub fields: BTreeMap<String, String>,
    /// Replaces the custom fields.
    pub custom: Vec<VaultCustomDraftDto>,
    /// `otpauth://` URI or Base32 secret; `None` keeps, empty removes.
    pub totp: Option<String>,
    /// `None` keeps the codes, otherwise replaces them.
    pub recovery_codes: Option<Vec<String>>,
}

/// Which secret to hand out.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum VaultSecretTargetDto {
    /// A secret type field.
    Field {
        /// Field key.
        name: String,
    },
    /// A custom field.
    Custom {
        /// Label.
        name: String,
    },
    /// The Base32 authenticator secret.
    TotpSecret,
    /// One recovery code.
    RecoveryCode {
        /// Position in the list.
        index: u32,
    },
}

/// Asks for one secret.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VaultRevealRequestDto {
    /// The item.
    pub id: Uuid,
    /// Which secret.
    pub target: VaultSecretTargetDto,
}

/// One secret value.
#[derive(Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VaultSecretDto {
    /// The secret.
    pub value: String,
}

/// Marks a recovery code.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VaultRecoveryCodeRequestDto {
    /// The item.
    pub id: Uuid,
    /// Position in the list.
    pub index: u32,
    /// Spent or not.
    pub used: bool,
}

/// The current authenticator code.
#[derive(Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VaultTotpCodeDto {
    /// The digits to type.
    pub code: String,
    /// Seconds it stays valid.
    pub remaining_seconds: u32,
    /// Length of the period in seconds.
    pub period_seconds: u32,
}

/// Options of the password generator.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VaultPasswordOptionsDto {
    /// Number of characters.
    pub length: u32,
    /// Include `a-z`.
    pub lowercase: bool,
    /// Include `A-Z`.
    pub uppercase: bool,
    /// Include `0-9`.
    pub digits: bool,
    /// Include punctuation.
    pub symbols: bool,
}
