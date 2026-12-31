//! A Linux Secret Service [`CredentialStore`] (task 0522): GNOME Keyring, KWallet (5.97 and
//! later) and KeePassXC through the freedesktop Secret Service D-Bus API, using the pure-Rust
//! `oo7` client. Each credential is one item with the attributes `application = procyon` and
//! `id = <credential id>`, labelled `Procyon: <label>`; unlocking is the service's own prompt.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use oo7::Keyring;
use zeroize::Zeroizing;

use crate::codec;
use crate::error::CredentialError;
use crate::fallback::{ConnectError, FallbackStore, KeepsReferences};
use crate::ids::CredentialRef;
use crate::store::{
    CredentialStorageKind, CredentialStore, ResolvedCredential, StoreCredentialRequest,
};

const APPLICATION: &str = "procyon";

/// Credentials kept in the desktop's Secret Service.
pub struct SecretServiceCredentialStore {
    keyring: Keyring,
}

fn unavailable(error: &oo7::Error) -> CredentialError {
    // oo7 errors name the D-Bus failure, never secret content.
    CredentialError::Unavailable(error.to_string())
}

impl SecretServiceCredentialStore {
    /// Connects to the Secret Service. Fails when none is running, so the caller can fall back
    /// to another store and warn.
    pub async fn connect() -> Result<Self, CredentialError> {
        let keyring = Keyring::new().await.map_err(|error| unavailable(&error))?;
        Ok(Self { keyring })
    }

    fn attributes(reference: &CredentialRef) -> [(&'static str, String); 2] {
        [
            ("application", APPLICATION.to_owned()),
            ("id", reference.to_string()),
        ]
    }
}

#[async_trait]
impl KeepsReferences for SecretServiceCredentialStore {
    async fn store_as(
        &self,
        reference: CredentialRef,
        request: StoreCredentialRequest,
    ) -> Result<(), CredentialError> {
        let blob = Zeroizing::new(codec::encode(&request.secret));
        self.keyring
            .create_item(
                &format!("Procyon: {}", request.label),
                &Self::attributes(&reference),
                oo7::Secret::blob(blob.as_slice()),
                true,
            )
            .await
            .map_err(|error| CredentialError::Backend(error.to_string()))?;
        Ok(())
    }
}

#[async_trait]
impl CredentialStore for SecretServiceCredentialStore {
    fn storage_kind(&self) -> CredentialStorageKind {
        CredentialStorageKind::SecretService
    }

    async fn store(
        &self,
        request: StoreCredentialRequest,
    ) -> Result<CredentialRef, CredentialError> {
        let reference = CredentialRef::new();
        self.store_as(reference, request).await?;
        Ok(reference)
    }

    async fn resolve(
        &self,
        reference: &CredentialRef,
    ) -> Result<ResolvedCredential, CredentialError> {
        let items = self
            .keyring
            .search_items(&Self::attributes(reference))
            .await
            .map_err(|error| unavailable(&error))?;
        let item = items.first().ok_or(CredentialError::NotFound {
            reference: *reference,
        })?;
        let secret = item
            .secret()
            .await
            .map_err(|error| CredentialError::Backend(error.to_string()))?;
        Ok(ResolvedCredential {
            secret: codec::decode(secret.as_bytes())?,
        })
    }

    async fn delete(&self, reference: &CredentialRef) -> Result<(), CredentialError> {
        let items = self
            .keyring
            .search_items(&Self::attributes(reference))
            .await
            .map_err(|error| unavailable(&error))?;
        if items.is_empty() {
            return Err(CredentialError::NotFound {
                reference: *reference,
            });
        }
        self.keyring
            .delete(&Self::attributes(reference))
            .await
            .map_err(|error| CredentialError::Backend(error.to_string()))
    }
}

/// Only an answer that nothing provides the service, or no session bus to ask, means there is
/// none; a service that crashes, hangs or refuses is there.
fn is_absent(cause: &oo7::zbus::Error) -> bool {
    use std::io::ErrorKind;
    match cause {
        oo7::zbus::Error::MethodError(name, ..) => matches!(
            name.as_str(),
            "org.freedesktop.DBus.Error.ServiceUnknown"
                | "org.freedesktop.DBus.Error.NameHasNoOwner"
        ),
        oo7::zbus::Error::FDO(error) => matches!(
            **error,
            oo7::zbus::fdo::Error::ServiceUnknown(_) | oo7::zbus::fdo::Error::NameHasNoOwner(_)
        ),
        oo7::zbus::Error::InputOutput(io) => {
            matches!(
                io.kind(),
                ErrorKind::NotFound | ErrorKind::ConnectionRefused
            )
        }
        oo7::zbus::Error::Address(_) => true,
        _ => false,
    }
}

/// Tells a computer with no Secret Service from one whose service does not answer now.
async fn connect_keyring() -> Result<SecretServiceCredentialStore, ConnectError> {
    let keyring = Keyring::new().await.map_err(|error| match &error {
        oo7::Error::DBus(
            oo7::dbus::Error::ZBus(cause)
            | oo7::dbus::Error::Service(oo7::dbus::ServiceError::ZBus(cause)),
        ) if is_absent(cause) => ConnectError::Absent(error.to_string()),
        _ => unavailable(&error).into(),
    })?;
    Ok(SecretServiceCredentialStore { keyring })
}

/// The Secret Service, connected on first use. Where there is none, a key file in
/// `data_directory`; while one does not answer, memory (task 0522).
#[must_use]
pub fn secret_service_or_key_file(data_directory: PathBuf) -> FallbackStore {
    FallbackStore::new(
        CredentialStorageKind::SecretService,
        Box::new(|| {
            Box::pin(async {
                let store = connect_keyring().await?;
                Ok(Arc::new(store) as Arc<dyn KeepsReferences>)
            })
        }),
    )
    .with_key_file(data_directory)
}

/// A keyring that answered but could not give the key is a failure, not an absent keyring.
fn not_unavailable(error: CredentialError) -> CredentialError {
    match error {
        CredentialError::Unavailable(reason) => CredentialError::Backend(reason),
        other => other,
    }
}

/// An encrypted credential file whose key is kept in the Secret Service (headless hosts such as
/// `fm-server` on a Linux machine with a keyring session). Where there is no Secret Service, a
/// key file beside `file`; while one does not answer, memory (task 0522). `key_reference_file` remembers which keyring item holds the
/// file's key.
#[must_use]
pub fn secret_service_keyed_file(file: PathBuf, key_reference_file: PathBuf) -> FallbackStore {
    let data_directory = file.parent().map(Path::to_owned).unwrap_or_default();
    FallbackStore::new(
        CredentialStorageKind::EncryptedFile,
        Box::new(move || {
            let (file, key_reference_file) = (file.clone(), key_reference_file.clone());
            Box::pin(async move {
                let keyring = connect_keyring().await?;
                let key = crate::keyring_key::key_from_keyring(&keyring, &key_reference_file)
                    .await
                    .map_err(not_unavailable)?;
                let store = crate::EncryptedFileCredentialStore::open(&file, key)?;
                Ok(Arc::new(store) as Arc<dyn KeepsReferences>)
            })
        }),
    )
    .with_key_file(data_directory)
}
