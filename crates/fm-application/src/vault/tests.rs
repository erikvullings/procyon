use std::collections::BTreeMap;
use std::time::Duration;

use fm_transport_dto::{
    VaultOpenRequestDto, VaultRecoveryCodeRequestDto, VaultRevealRequestDto,
    VaultSaveItemRequestDto, VaultSecretTargetDto,
};
use fm_vault::WorkFactor;

use super::VaultService;
use crate::ApplicationError;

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
