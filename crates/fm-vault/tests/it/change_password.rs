//! Changing the master password (task 0556).
#![allow(clippy::unwrap_used, missing_docs)]

use fm_vault::{Vault, VaultError, WorkFactor};

const FAST: WorkFactor = WorkFactor::INSECURE_FOR_TESTS;

fn temp() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vault.toml.age");
    (dir, path)
}

#[test]
fn the_new_password_opens_the_file_and_the_old_one_nothing_left_behind() {
    let (_dir, path) = temp();
    let mut vault = Vault::create(&path, "old", FAST).unwrap();
    vault.change_password("old", "new").unwrap();
    let backup = Vault::backup_path(&path);
    for file in [&path, &backup] {
        assert!(matches!(
            Vault::open(file, "old", FAST),
            Err(VaultError::WrongPassword)
        ));
        Vault::open(file, "new", FAST).unwrap();
    }
    // Later saves use the new password too.
    vault.change_password("new", "newer").unwrap();
    Vault::open(&path, "newer", FAST).unwrap();
}

#[test]
fn a_wrong_or_empty_password_changes_nothing() {
    let (_dir, path) = temp();
    let mut vault = Vault::create(&path, "old", FAST).unwrap();
    let before = std::fs::read(&path).unwrap();
    assert!(matches!(
        vault.change_password("nope", "new"),
        Err(VaultError::WrongPassword)
    ));
    assert!(matches!(
        vault.change_password("old", ""),
        Err(VaultError::EmptyPassword)
    ));
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn a_file_changed_elsewhere_is_not_overwritten() {
    let (_dir, path) = temp();
    let mut vault = Vault::create(&path, "old", FAST).unwrap();
    std::fs::write(&path, b"from another program").unwrap();
    assert!(matches!(
        vault.change_password("old", "new"),
        Err(VaultError::ChangedOnDisk)
    ));
    assert_eq!(std::fs::read(&path).unwrap(), b"from another program");
}
