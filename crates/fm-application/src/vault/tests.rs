use std::collections::BTreeMap;
use std::time::Duration;

use fm_transport_dto::{
    VaultChangePasswordRequestDto, VaultImportRequestDto, VaultOpenRequestDto, VaultPathRequestDto,
    VaultRecoveryCodeRequestDto, VaultRevealRequestDto, VaultSaveItemRequestDto,
    VaultSecretTargetDto,
};
use fm_vault::WorkFactor;

use super::{KeyStoreError, VaultKeyStore, VaultService};
use crate::ApplicationError;
use std::sync::Arc;

fn service(dir: &std::path::Path) -> VaultService {
    VaultService::with_work_factor(dir, None, WorkFactor::INSECURE_FOR_TESTS)
}

fn open(dir: &std::path::Path, password: &str) -> VaultOpenRequestDto {
    VaultOpenRequestDto {
        path: dir.join("v.age").display().to_string(),
        password: password.into(),
    }
}

fn website() -> VaultSaveItemRequestDto {
    VaultSaveItemRequestDto {
        id: None,
        expected_modified: None,
        kind: "website".into(),
        title: "Site".into(),
        tags: Vec::new(),
        notes: String::new(),
        fields: BTreeMap::from([
            ("username".into(), "ann".into()),
            ("password".into(), "s3cret".into()),
        ]),
        custom: Vec::new(),
        totp: Some("JBSWY3DPEHPK3PXP".into()),
        recovery_codes: Some(vec!["rec-1".into()]),
    }
}

fn reason(error: ApplicationError) -> String {
    match error {
        ApplicationError::Rejected(rejection) => rejection.reason,
        other => panic!("not a rejection: {other:?}"),
    }
}

#[tokio::test]
async fn details_and_lists_carry_no_secrets_and_reveal_hands_out_one() {
    let dir = tempfile::tempdir().unwrap();
    let vault = service(dir.path());
    vault.create(open(dir.path(), "master")).await.unwrap();
    let item = vault.save_item(website()).await.unwrap();

    let list = vault.search(String::new()).await.unwrap();
    let text = serde_json::to_string(&(&list, &item)).unwrap();
    for secret in ["s3cret", "JBSWY3DPEHPK3PXP", "rec-1"] {
        assert!(!text.contains(secret), "{secret} left the backend");
    }
    assert_eq!(list.items[0].subtitle, "ann");

    let target = VaultSecretTargetDto::Field {
        name: "password".into(),
    };
    let secret = vault
        .reveal(VaultRevealRequestDto {
            id: item.id,
            target,
        })
        .await
        .unwrap();
    assert_eq!(secret.value, "s3cret");
    assert_eq!(vault.totp_code(item.id).await.unwrap().code.len(), 6);
    let marked = vault
        .set_recovery_code_used(VaultRecoveryCodeRequestDto {
            id: item.id,
            index: 0,
            used: true,
        })
        .await
        .unwrap();
    assert_eq!(marked.recovery_codes_used, [true]);
}

#[tokio::test]
async fn a_locked_vault_refuses_and_the_chosen_file_is_remembered() {
    let dir = tempfile::tempdir().unwrap();
    let vault = service(dir.path());
    vault.create(open(dir.path(), "master")).await.unwrap();
    assert!(!vault.lock().await.unlocked);
    assert_eq!(
        reason(vault.search(String::new()).await.unwrap_err()),
        "vaultLocked"
    );

    let again = service(dir.path());
    let status = again.status().await;
    assert!(status.exists && !status.unlocked);
    assert_eq!(status.path, Some(open(dir.path(), "").path));
    assert_eq!(
        reason(again.unlock(open(dir.path(), "wrong")).await.err().unwrap()),
        "vaultWrongPassword"
    );
    assert!(
        again
            .unlock(open(dir.path(), "master"))
            .await
            .unwrap()
            .unlocked
    );
}

#[tokio::test(start_paused = true)]
async fn the_vault_locks_after_the_idle_time_and_polling_a_code_does_not_keep_it_open() {
    let dir = tempfile::tempdir().unwrap();
    let vault = service(dir.path());
    vault.create(open(dir.path(), "master")).await.unwrap();
    let item = vault.save_item(website()).await.unwrap();
    vault.set_idle_minutes(1).await.unwrap();

    tokio::time::advance(Duration::from_secs(40)).await;
    vault.totp_code(item.id).await.unwrap();
    tokio::time::advance(Duration::from_secs(25)).await;
    assert_eq!(
        reason(vault.totp_code(item.id).await.err().unwrap()),
        "vaultLocked"
    );
}

#[tokio::test]
async fn a_relative_path_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let request = VaultOpenRequestDto {
        path: "vault.age".into(),
        password: "x".into(),
    };
    let error = service(dir.path()).create(request).await.err().unwrap();
    assert_eq!(reason(error), "vaultPathInvalid");
}

#[tokio::test]
async fn a_lock_during_an_unlock_is_not_undone() {
    let dir = tempfile::tempdir().unwrap();
    let vault = service(dir.path());
    vault.create(open(dir.path(), "master")).await.unwrap();
    vault.lock().await;

    let (status, _) = tokio::join!(biased; vault.unlock(open(dir.path(), "master")), vault.lock());

    assert!(!status.unwrap().unlocked);
}

#[tokio::test]
async fn a_probe_says_whether_a_vault_file_is_there() {
    let dir = tempfile::tempdir().unwrap();
    let vault = service(dir.path());
    let request = |path: String| fm_transport_dto::VaultPathRequestDto { path };
    let chosen = open(dir.path(), "master").path;

    assert!(!vault.probe(request(chosen.clone())).await.unwrap().exists);
    vault.create(open(dir.path(), "master")).await.unwrap();

    assert!(vault.probe(request(chosen)).await.unwrap().exists);
    assert!(vault.probe(request("relative".to_owned())).await.is_err());
}

/// A key store in memory; `presence` stands for the person at the machine.
#[derive(Default)]
struct FakeKeyStore {
    stored: std::sync::Mutex<BTreeMap<std::path::PathBuf, String>>,
    presence_refused: std::sync::atomic::AtomicBool,
    /// Holds a prompt open: reached once it is shown, then answered.
    prompt: std::sync::Mutex<Option<(Arc<std::sync::Barrier>, Arc<std::sync::Barrier>)>>,
}

impl FakeKeyStore {
    fn stored(&self) -> Vec<String> {
        self.stored.lock().unwrap().values().cloned().collect()
    }
}

impl VaultKeyStore for FakeKeyStore {
    fn is_available(&self) -> bool {
        true
    }

    fn store(&self, vault: &std::path::Path, password: &str) -> Result<(), KeyStoreError> {
        let mut stored = self.stored.lock().unwrap();
        stored.insert(vault.to_owned(), password.to_owned());
        Ok(())
    }

    fn retrieve(
        &self,
        vault: &std::path::Path,
    ) -> Result<zeroize::Zeroizing<String>, KeyStoreError> {
        let prompt = self.prompt.lock().unwrap().take();
        if let Some((shown, answered)) = prompt {
            shown.wait();
            answered.wait();
        }
        if self
            .presence_refused
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            return Err(KeyStoreError::Cancelled);
        }
        let stored = self.stored.lock().unwrap();
        let password = stored.get(vault).ok_or(KeyStoreError::Missing)?;
        Ok(zeroize::Zeroizing::new(password.clone()))
    }

    fn remove(&self, vault: &std::path::Path) -> Result<(), KeyStoreError> {
        self.stored.lock().unwrap().remove(vault);
        Ok(())
    }
}

fn file(dir: &std::path::Path) -> VaultPathRequestDto {
    VaultPathRequestDto {
        path: dir.join("v.age").display().to_string(),
    }
}

fn change(current: &str, new: &str) -> VaultChangePasswordRequestDto {
    VaultChangePasswordRequestDto {
        current_password: current.into(),
        new_password: new.into(),
    }
}

fn with_key_store(dir: &std::path::Path) -> (VaultService, Arc<FakeKeyStore>) {
    let store = Arc::new(FakeKeyStore::default());
    let mut vault = service(dir);
    vault.set_key_store(store.clone());
    (vault, store)
}

#[tokio::test(start_paused = true)]
async fn a_new_password_replaces_the_old_one_and_the_stored_one() {
    let dir = tempfile::tempdir().unwrap();
    let (vault, store) = with_key_store(dir.path());
    vault.create(open(dir.path(), "old")).await.unwrap();
    assert!(vault.set_keychain(true).await.unwrap().keychain_enabled);

    let wrong = vault.change_password(change("nope", "new")).await;
    assert_eq!(reason(wrong.unwrap_err()), "vaultWrongPassword");
    assert_eq!(store.stored(), ["old"]);

    vault.change_password(change("old", "new")).await.unwrap();
    assert_eq!(store.stored(), ["new"]);
    vault.lock().await;
    let old = vault.unlock(open(dir.path(), "old")).await;
    assert_eq!(reason(old.unwrap_err()), "vaultWrongPassword");
    vault.unlock(open(dir.path(), "new")).await.unwrap();

    vault.lock().await;
    let locked = vault.change_password(change("new", "newer")).await;
    assert_eq!(reason(locked.unwrap_err()), "vaultLocked");
}

#[tokio::test(start_paused = true)]
async fn the_key_store_unlocks_only_what_it_was_turned_on_for_and_only_when_confirmed() {
    let dir = tempfile::tempdir().unwrap();
    let (vault, store) = with_key_store(dir.path());
    vault.create(open(dir.path(), "master")).await.unwrap();
    let off = vault.unlock_with_keychain(file(dir.path())).await;
    assert_eq!(reason(off.unwrap_err()), "vaultKeychainStale");

    vault.set_keychain(true).await.unwrap();
    vault.lock().await;
    store
        .presence_refused
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let refused = vault.unlock_with_keychain(file(dir.path())).await;
    assert_eq!(reason(refused.unwrap_err()), "vaultKeychainCancelled");
    assert!(!vault.status().await.unlocked);

    store
        .presence_refused
        .store(false, std::sync::atomic::Ordering::Relaxed);
    let opened = vault.unlock_with_keychain(file(dir.path())).await.unwrap();
    assert!(opened.unlocked);

    assert!(!vault.set_keychain(false).await.unwrap().keychain_enabled);
    assert!(store.stored().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_stored_password_that_no_longer_opens_the_vault_is_forgotten() {
    let dir = tempfile::tempdir().unwrap();
    let (vault, store) = with_key_store(dir.path());
    vault.create(open(dir.path(), "master")).await.unwrap();
    vault.set_keychain(true).await.unwrap();
    vault.lock().await;
    store
        .store(&dir.path().join("v.age"), "from before")
        .unwrap();

    let stale = vault.unlock_with_keychain(file(dir.path())).await;

    assert_eq!(reason(stale.unwrap_err()), "vaultKeychainStale");
    assert!(store.stored().is_empty());
    assert!(!vault.status().await.keychain_enabled);
}

#[tokio::test]
async fn a_host_without_a_key_store_reads_no_stored_password() {
    let dir = tempfile::tempdir().unwrap();
    let vault = service(dir.path());
    let status = vault.create(open(dir.path(), "master")).await.unwrap();
    assert!(!status.keychain_available);
    for refused in [
        vault.set_keychain(true).await,
        vault.unlock_with_keychain(file(dir.path())).await,
    ] {
        assert_eq!(reason(refused.unwrap_err()), "vaultKeychainUnavailable");
    }
}

#[tokio::test]
async fn an_import_is_previewed_without_secrets_and_refuses_a_changed_file() {
    let dir = tempfile::tempdir().unwrap();
    let vault = service(dir.path());
    vault.create(open(dir.path(), "master")).await.unwrap();
    let export = dir.path().join("passwords.csv");
    std::fs::write(
        &export,
        "url,username,password\nhttps://a.example,ann,s3cret\nhttps://b.example,ann,\n",
    )
    .unwrap();
    let request = |digest: Option<String>| VaultImportRequestDto {
        path: export.display().to_string(),
        digest,
    };

    let preview = vault.preview_import(request(None)).await.unwrap();
    assert_eq!((preview.entries.len(), preview.rejected.len()), (1, 1));
    assert!(!serde_json::to_string(&preview).unwrap().contains("s3cret"));
    assert!(vault.search(String::new()).await.unwrap().items.is_empty());

    let unseen = vault.import(request(None)).await;
    assert_eq!(reason(unseen.map(drop).unwrap_err()), "vaultImportChanged");
    let added = vault
        .import(request(Some(preview.digest.clone())))
        .await
        .unwrap();
    assert_eq!(added.added, 1);

    std::fs::write(&export, "url,username,password\nhttps://c.example,ann,x\n").unwrap();
    let changed = vault.import(request(Some(preview.digest))).await;
    assert_eq!(reason(changed.map(drop).unwrap_err()), "vaultImportChanged");

    std::fs::write(&export, "nothing of the kind").unwrap();
    let unknown = vault.preview_import(request(None)).await;
    assert_eq!(reason(unknown.map(drop).unwrap_err()), "vaultImportUnknown");

    let missing = vault
        .preview_import(VaultImportRequestDto {
            path: dir.path().display().to_string(),
            digest: None,
        })
        .await;
    assert_eq!(
        reason(missing.map(drop).unwrap_err()),
        "vaultImportFileFailed"
    );
}

#[tokio::test(start_paused = true)]
async fn a_lock_during_the_presence_prompt_is_not_undone() {
    let dir = tempfile::tempdir().unwrap();
    let (vault, store) = with_key_store(dir.path());
    vault.create(open(dir.path(), "master")).await.unwrap();
    vault.set_keychain(true).await.unwrap();
    vault.lock().await;
    let vault = Arc::new(vault);
    let (prompted, answer) = (
        Arc::new(std::sync::Barrier::new(2)),
        Arc::new(std::sync::Barrier::new(2)),
    );
    *store.prompt.lock().unwrap() = Some((prompted.clone(), answer.clone()));

    let (unlocking, request) = (vault.clone(), file(dir.path()));
    let unlock = tokio::spawn(async move { unlocking.unlock_with_keychain(request).await });
    tokio::task::spawn_blocking(move || prompted.wait())
        .await
        .unwrap();
    vault.lock().await;
    tokio::task::spawn_blocking(move || answer.wait())
        .await
        .unwrap();

    assert!(!unlock.await.unwrap().unwrap().unlocked);
    assert!(!vault.status().await.unlocked);
}
