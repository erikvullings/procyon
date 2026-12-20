//! The Secret Service store against a real session bus (task 0522).
//!
//! Needs a D-Bus session with an unlocked keyring, which CI provides with
//! `dbus-run-session` and `gnome-keyring-daemon --unlock`; see `.github/workflows/ci.yml`.
//! Everywhere else the tests return at once, unless `PROCYON_TEST_SECRET_SERVICE=1` says the
//! service must be there (then a missing one is a failure, not a skip).
#![cfg(target_os = "linux")]

use fm_credentials::{
    CredentialError, CredentialStorageKind, CredentialStore, EncryptedFileCredentialStore,
    SecretMaterial, SecretServiceCredentialStore, StoreCredentialRequest, key_from_keyring,
};

fn required() -> bool {
    std::env::var_os("PROCYON_TEST_SECRET_SERVICE").is_some_and(|value| value == "1")
}

async fn connect() -> Option<SecretServiceCredentialStore> {
    match SecretServiceCredentialStore::connect().await {
        Ok(store) => Some(store),
        Err(error) if required() => panic!("a Secret Service was required but not found: {error}"),
        Err(_) => None,
    }
}

#[tokio::test]
async fn a_credential_round_trips_and_is_deleted() {
    let Some(store) = connect().await else {
        return;
    };
    assert_eq!(store.storage_kind(), CredentialStorageKind::SecretService);

    let reference = store
        .store(StoreCredentialRequest::new(
            "ci test",
            SecretMaterial::password("correct horse"),
        ))
        .await
        .expect("stored");
    let resolved = store.resolve(&reference).await.expect("resolved");
    assert_eq!(resolved.secret, SecretMaterial::password("correct horse"));

    store.delete(&reference).await.expect("deleted");
    assert!(matches!(
        store.resolve(&reference).await,
        Err(CredentialError::NotFound { .. })
    ));
}

#[tokio::test]
async fn the_credential_file_key_can_live_in_the_keyring() {
    let Some(keyring) = connect().await else {
        return;
    };
    let dir = tempfile::tempdir().expect("dir");
    let reference_file = dir.path().join("credentials.key-ref");
    let file = dir.path().join("credentials.enc");

    let key = key_from_keyring(&keyring, &reference_file)
        .await
        .expect("key");
    let store = EncryptedFileCredentialStore::open(&file, key).expect("opens");
    let reference = store
        .store(StoreCredentialRequest::new(
            "ci test",
            SecretMaterial::password("hunter2"),
        ))
        .await
        .expect("stored");
    drop(store);

    let key = key_from_keyring(&keyring, &reference_file)
        .await
        .expect("same key");
    let reopened = EncryptedFileCredentialStore::open(&file, key).expect("reopens");
    assert!(reopened.resolve(&reference).await.is_ok());
}
