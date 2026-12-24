//! The vault's master password in the macOS Keychain, handed out only after the person confirms
//! their presence (task 0557).
//!
//! A Keychain item that the system itself guards with Touch ID needs a provisioning profile's
//! entitlement, which Developer ID and development builds do not have (`errSecMissingEntitlement`).
//! So this is a normal login Keychain item, which other programs cannot read without the user's
//! leave, and Procyon asks for Touch ID or the login password before it reads it.

use std::path::Path;
use std::sync::Arc;

use fm_application::{FileManagerService, KeyStoreError, VaultKeyStore};
use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};
use zeroize::Zeroizing;

const SERVICE: &str = "nl.erikvullings.procyon.vault";
/// `errSecItemNotFound`; see `fm-credentials-macos`.
const NOT_FOUND: i32 = -25300;

struct Keychain;

fn account(vault: &Path) -> String {
    vault.to_string_lossy().into_owned()
}

impl VaultKeyStore for Keychain {
    fn is_available(&self) -> bool {
        fm_platform_macos::can_confirm_presence()
    }

    fn store(&self, vault: &Path, password: &str) -> Result<(), KeyStoreError> {
        set_generic_password(SERVICE, &account(vault), password.as_bytes())
            .map_err(|_| KeyStoreError::Failed)
    }

    fn retrieve(&self, vault: &Path) -> Result<Zeroizing<String>, KeyStoreError> {
        if !fm_platform_macos::confirm_presence("unlock your vault") {
            return Err(KeyStoreError::Cancelled);
        }
        let bytes = get_generic_password(SERVICE, &account(vault)).map_err(|error| {
            if error.code() == NOT_FOUND {
                KeyStoreError::Missing
            } else {
                KeyStoreError::Failed
            }
        })?;
        String::from_utf8(bytes)
            .map(Zeroizing::new)
            .map_err(|_| KeyStoreError::Missing)
    }

    fn remove(&self, vault: &Path) -> Result<(), KeyStoreError> {
        match delete_generic_password(SERVICE, &account(vault)) {
            Err(error) if error.code() != NOT_FOUND => Err(KeyStoreError::Failed),
            _ => Ok(()),
        }
    }
}

/// Lets the service keep vault passwords in the Keychain.
pub(crate) fn attach(service: FileManagerService) -> FileManagerService {
    service.with_vault_key_store(Arc::new(Keychain))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without the prompt, which needs a person.
    #[test]
    fn a_stored_password_is_replaced_and_removed() {
        let vault = Path::new("/made-up/procyon-vault-keychain-test");
        Keychain.store(vault, "one").unwrap();
        Keychain.store(vault, "two").unwrap();
        let stored = get_generic_password(SERVICE, &account(vault));
        // Removed before asserting, so a failure leaves nothing behind.
        Keychain.remove(vault).unwrap();
        assert_eq!(stored.unwrap(), b"two");
        Keychain.remove(vault).unwrap();
    }
}
