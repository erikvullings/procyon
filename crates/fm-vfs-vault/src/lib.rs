//! Cryptomator vaults (format 8, `SIV_GCM`) as a filesystem provider stacked on another location
//! (task 0535). The format is described in `docs/architecture/vault-format.md`.

pub mod content;
mod error;
pub mod keys;
pub mod names;
mod provider;

pub use error::VaultError;
pub use keys::{MasterKeys, ScryptCost};
pub use provider::{SCHEME, Underlying, VaultProvider};
