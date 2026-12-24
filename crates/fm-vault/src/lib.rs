//! A small encrypted vault (task 0555): logins, authenticator codes, recovery codes and private
//! notes in one TOML document, encrypted as a whole with `age` and a master password.
//!
//! This is the person's own data and has nothing to do with `fm-credentials`, which holds the
//! secrets Procyon uses for its own connections.

mod error;
mod generator;
mod import;
mod model;
mod totp;
mod vault;

pub use error::VaultError;
pub use generator::{PasswordOptions, generate_password};
pub use import::{ImportFile, ImportFormat, ImportRejection, ImportStatus, Rejected, parse_import};
pub use model::{
    CustomDraft, CustomField, FieldSpec, ITEM_TYPES, Item, ItemDraft, ItemType, RecoveryCode,
    field_is_secret,
};
pub use totp::{Totp, TotpAlgorithm, TotpCode};
pub use vault::{Vault, WorkFactor};
