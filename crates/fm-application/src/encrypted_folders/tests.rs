use std::sync::Arc;

use fm_credentials::{CredentialStore, InMemoryCredentialStore};
use fm_domain::Location;
use fm_events::EventBus;
use fm_transport_dto::{
    EncryptedFolderOpenRequestDto, EncryptedFolderPassphraseRequestDto, LocationDto,
};
use fm_vfs::FileSystemProvider;
use fm_vfs_local::LocalFileSystemProvider;
use fm_vfs_vault::{ScryptCost, VaultProvider};

use super::EncryptedFolderService;
use crate::ApplicationError;

struct Fixture {
    settings: tempfile::TempDir,
    _vault: tempfile::TempDir,
    credentials: Arc<dyn CredentialStore>,
    folder: LocationDto,
}

impl Fixture {
    fn new() -> Self {
        let vault = tempfile::tempdir().expect("temp dir");
        let path = vault.path().canonicalize().expect("temp path");
        Self {
            settings: tempfile::tempdir().expect("temp dir"),
            credentials: Arc::new(InMemoryCredentialStore::default()),
            folder: Location::from_native_path(&path).expect("location").into(),
            _vault: vault,
        }
    }

    fn service(&self) -> EncryptedFolderService {
        let local: Arc<dyn FileSystemProvider> = Arc::new(LocalFileSystemProvider);
        let provider = VaultProvider::new(Arc::new(move |_| Ok(local.clone())))
            .with_scrypt_cost(ScryptCost { n: 16, r: 8 });
        EncryptedFolderService::new(
            self.settings.path(),
            Arc::new(provider),
            self.credentials.clone(),
            EventBus::default(),
        )
    }

    fn open(&self, passphrase: Option<&str>, remember: bool) -> EncryptedFolderOpenRequestDto {
        EncryptedFolderOpenRequestDto {
            folder: self.folder.clone(),
            passphrase: passphrase.map(str::to_owned),
            remember,
        }
    }
}

fn reason(error: ApplicationError) -> String {
    match error {
        ApplicationError::Rejected(rejection) => rejection.reason,
        other => panic!("not a rejection: {other:?}"),
    }
}

#[tokio::test]
async fn remembered_keys_reopen_a_vault_and_no_passphrase_is_stored() {
    let fixture = Fixture::new();
    let service = fixture.service();
    service
        .create(fixture.open(Some("correct horse"), false))
        .await
        .expect("created");
    assert!(service.status().remembered.is_empty());
    let without = service.unlock(fixture.open(None, false)).await;
    assert_eq!(
        reason(without.map(drop).unwrap_err()),
        "encryptedFolderWrongSecret"
    );

    service
        .unlock(fixture.open(Some("correct horse"), true))
        .await
        .expect("unlocked");
    let written = std::fs::read_to_string(fixture.settings.path().join("encrypted-folders.json"))
        .expect("settings");
    assert!(!written.contains("correct horse"));

    let restarted = fixture.service();
    let opened = restarted
        .unlock(fixture.open(None, false))
        .await
        .expect("remembered");
    assert_eq!(restarted.status().unlocked.len(), 1);

    restarted.lock(opened.location.into());
    assert!(restarted.status().unlocked.is_empty());
    restarted
        .unlock(fixture.open(Some("correct horse"), false))
        .await
        .expect("unlocked");
    assert!(
        restarted.status().remembered.is_empty(),
        "not asked for again, so forgotten"
    );
}

#[tokio::test]
async fn weak_and_wrong_passphrases_are_refused() {
    let fixture = Fixture::new();
    let service = fixture.service();
    assert!(
        service
            .create(fixture.open(Some("short"), false))
            .await
            .is_err()
    );
    let none = service
        .unlock(fixture.open(Some("correct horse"), false))
        .await;
    assert_eq!(
        reason(none.map(drop).unwrap_err()),
        "encryptedFolderUnavailable"
    );

    let created = service
        .create(fixture.open(Some("correct horse"), false))
        .await
        .expect("created");
    let again = service
        .create(fixture.open(Some("correct horse"), false))
        .await;
    assert_eq!(
        reason(again.map(drop).unwrap_err()),
        "encryptedFolderUnavailable"
    );
    let wrong = service
        .unlock(fixture.open(Some("battery staple"), false))
        .await;
    assert_eq!(
        reason(wrong.map(drop).unwrap_err()),
        "encryptedFolderWrongSecret"
    );

    service
        .change_passphrase(EncryptedFolderPassphraseRequestDto {
            folder: fixture.folder.clone(),
            current: None,
            recovery_key: Some(created.recovery_key),
            next: "battery staple".to_owned(),
        })
        .await
        .expect("reset");
    service
        .unlock(fixture.open(Some("battery staple"), false))
        .await
        .expect("unlocked");
}
