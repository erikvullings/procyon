use thiserror::Error;

/// Why a vault could not be opened, read or written. No variant carries key material or names.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum VaultError {
    /// The passphrase does not unwrap the masterkeys.
    #[error("the passphrase is wrong")]
    WrongPassphrase,
    /// The recovery key is mistyped or belongs to another vault.
    #[error("the recovery key is not valid for this vault")]
    WrongRecoveryKey,
    /// A valid vault using something Procyon does not implement.
    #[error("unsupported vault: {0}")]
    Unsupported(&'static str),
    /// A file of the vault is missing its shape, its signature or its authentication tag.
    #[error("damaged or tampered vault data: {0}")]
    Damaged(&'static str),
    /// The operating system gave no random bytes.
    #[error("no secure random numbers are available")]
    NoRandomness,
}
