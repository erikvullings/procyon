/// What can go wrong with a vault. No variant carries vault content.
#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    /// The master password does not open the file.
    #[error("the master password is wrong")]
    WrongPassword,
    /// A vault needs a master password.
    #[error("the master password must not be empty")]
    EmptyPassword,
    /// Creating would replace an existing file.
    #[error("a file already exists there")]
    AlreadyExists,
    /// There is no vault file.
    #[error("the vault file does not exist")]
    Missing,
    /// The file is not an intact vault.
    #[error("the vault file is damaged or is not a vault")]
    Damaged,
    /// The file was written by a newer version.
    #[error("the vault file is from a newer version")]
    NewerVersion,
    /// Something else (a sync client, another process) changed the file.
    #[error("the vault file was changed elsewhere; reload it first")]
    ChangedOnDisk,
    /// No such item or recovery code.
    #[error("the item was not found")]
    NotFound,
    /// An item needs a title and a type.
    #[error("an item needs a title and a type")]
    InvalidItem,
    /// Two custom fields of an item share a name.
    #[error("custom field names must be different")]
    DuplicateField,
    /// The item changed since the edit started.
    #[error("the item was changed since it was opened")]
    ItemChanged,
    /// Not an `otpauth://totp` URI or a Base32 secret.
    #[error("this is not a usable authenticator secret")]
    InvalidTotp,
    /// The generator cannot satisfy these options.
    #[error("these password options cannot be used")]
    InvalidPasswordOptions,
    /// The vault would no longer fit the size it can be read at.
    #[error("the vault would become too large")]
    TooLarge,
    /// Not an export this version can read.
    #[error("this is not an export that can be imported")]
    UnknownImport,
    /// The export is protected by a password of its own.
    #[error("the export is encrypted; export it without encryption")]
    EncryptedImport,
    /// The file system refused.
    #[error("the vault file could not be read or written: {0}")]
    Io(#[from] std::io::Error),
}
