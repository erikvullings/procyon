//! Behaviour of the vault file: locking, items, round trips and safe saving.
#![allow(clippy::unwrap_used, missing_docs)]

use std::collections::BTreeMap;

use fm_vault::{CustomDraft, ItemDraft, Vault, VaultError, WorkFactor};

const FAST: WorkFactor = WorkFactor::INSECURE_FOR_TESTS;

fn draft(kind: &str, title: &str, fields: &[(&str, &str)]) -> ItemDraft {
    ItemDraft {
        id: None,
        expected_modified: None,
        kind: kind.into(),
        title: title.into(),
        tags: Vec::new(),
        notes: String::new(),
        fields: fields
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect::<BTreeMap<_, _>>(),
        custom: Vec::new(),
        totp: None,
        recovery_codes: None,
    }
}

fn temp() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vault.toml.age");
    (dir, path)
}

#[test]
fn create_then_open_returns_the_items_and_the_file_holds_no_plain_text() {
    let (_dir, path) = temp();
    let mut vault = Vault::create(&path, "master", FAST).unwrap();
    let id = vault
        .save_item(draft(
            "website",
            "Example",
            &[("username", "ann"), ("password", "hunter2")],
        ))
        .unwrap();
    drop(vault);

    let bytes = std::fs::read(&path).unwrap();
    assert!(bytes.starts_with(b"age-encryption.org/v1"));
    for plain in [&b"hunter2"[..], b"Example", b"ann"] {
        assert!(!bytes.windows(plain.len()).any(|window| window == plain));
    }
    let vault = Vault::open(&path, "master", FAST).unwrap();
    assert_eq!(vault.item(id).unwrap().field("password"), Some("hunter2"));
}

#[test]
fn a_wrong_password_fails_and_leaves_the_file_unchanged() {
    let (_dir, path) = temp();
    drop(Vault::create(&path, "master", FAST).unwrap());
    let before = std::fs::read(&path).unwrap();
    assert!(matches!(
        Vault::open(&path, "other", FAST),
        Err(VaultError::WrongPassword)
    ));
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn create_never_overwrites_and_needs_a_password() {
    let (_dir, path) = temp();
    drop(Vault::create(&path, "master", FAST).unwrap());
    assert!(matches!(
        Vault::create(&path, "x", FAST),
        Err(VaultError::AlreadyExists)
    ));
    let (_dir2, other) = temp();
    assert!(matches!(
        Vault::create(&other, "", FAST),
        Err(VaultError::EmptyPassword)
    ));
    assert!(!other.exists());
}

#[test]
fn an_edit_changes_only_the_fields_it_names() {
    let (_dir, path) = temp();
    let mut vault = Vault::create(&path, "master", FAST).unwrap();
    let mut first = draft("computer", "Box", &[("host", "box"), ("password", "p1")]);
    first.custom = vec![CustomDraft {
        name: "pin".into(),
        value: Some("1234".into()),
        secret: true,
    }];
    let id = vault.save_item(first).unwrap();

    let mut edit = draft("computer", "Box 2", &[("host", "")]);
    edit.id = Some(id);
    edit.custom = vec![CustomDraft {
        name: "pin".into(),
        value: None,
        secret: true,
    }];
    vault.save_item(edit).unwrap();

    let item = vault.item(id).unwrap();
    assert_eq!(item.title, "Box 2");
    assert_eq!(item.field("password"), Some("p1"));
    assert_eq!(item.field("host"), None);
    assert_eq!(item.custom[0].value, "1234");
}

#[test]
fn search_covers_titles_tags_and_open_fields_but_never_secrets() {
    let (_dir, path) = temp();
    let mut vault = Vault::create(&path, "master", FAST).unwrap();
    let mut bank = draft(
        "website",
        "Bank",
        &[("username", "ann@x.org"), ("password", "zebra")],
    );
    bank.tags = vec!["Money".into()];
    vault.save_item(bank).unwrap();
    vault.save_item(draft("note", "Alarm", &[])).unwrap();

    let titles = |query: &str| {
        vault
            .search(query)
            .iter()
            .map(|item| item.title.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(titles(""), ["Alarm", "Bank"]);
    assert_eq!(titles("money"), ["Bank"]);
    assert_eq!(titles("ANN@"), ["Bank"]);
    assert!(titles("zebra").is_empty());
}

#[test]
fn recovery_codes_can_be_marked_used_and_stay_used_across_an_edit() {
    let (_dir, path) = temp();
    let mut vault = Vault::create(&path, "master", FAST).unwrap();
    let mut first = draft("website", "Git", &[]);
    first.recovery_codes = Some(vec!["aaa".into(), "bbb".into()]);
    let id = vault.save_item(first).unwrap();
    vault.set_recovery_code_used(id, 1, true).unwrap();

    let mut edit = draft("website", "Git", &[]);
    edit.id = Some(id);
    edit.recovery_codes = Some(vec!["ccc".into(), "bbb".into()]);
    vault.save_item(edit).unwrap();

    let used: Vec<bool> = vault
        .item(id)
        .unwrap()
        .recovery_codes
        .iter()
        .map(|c| c.used)
        .collect();
    assert_eq!(used, [false, true]);
    assert!(matches!(
        vault.set_recovery_code_used(id, 9, true),
        Err(VaultError::NotFound)
    ));
}

#[test]
fn deleting_removes_the_item_and_the_previous_version_is_kept() {
    let (_dir, path) = temp();
    let mut vault = Vault::create(&path, "master", FAST).unwrap();
    let id = vault.save_item(draft("note", "Gone", &[])).unwrap();
    vault.delete_item(id).unwrap();
    assert!(vault.item(id).is_none());
    assert!(matches!(vault.delete_item(id), Err(VaultError::NotFound)));

    let previous = Vault::open(Vault::backup_path(&path), "master", FAST).unwrap();
    assert_eq!(previous.search("").len(), 1);
}

#[test]
fn a_change_from_elsewhere_is_not_overwritten() {
    let (_dir, path) = temp();
    let mut mine = Vault::create(&path, "master", FAST).unwrap();
    let mut theirs = Vault::open(&path, "master", FAST).unwrap();
    theirs.save_item(draft("note", "Theirs", &[])).unwrap();

    let refused = mine.save_item(draft("note", "Mine", &[]));
    assert!(matches!(refused, Err(VaultError::ChangedOnDisk)));
    assert!(mine.search("").is_empty(), "a refused edit is rolled back");

    mine.reload().unwrap();
    mine.save_item(draft("note", "Mine", &[])).unwrap();
    assert_eq!(mine.search("").len(), 2);
}

#[test]
fn unknown_fields_and_item_types_survive_a_round_trip() {
    let (_dir, path) = temp();
    let text = r#"
version = 1
from_the_future = "kept"

[[items]]
id = "7e1f3c9a-1b1e-4b7e-9d59-6d6f2a9d9a10"
kind = "passkey"
title = "New kind"
created = "2026-01-01T00:00:00Z"
modified = "2026-01-01T00:00:00Z"
shiny = 3
since = 2026-01-02T03:04:05Z

[items.fields]
blob = "abc"
"#;
    Vault::write_plain_for_tests(&path, "master", FAST, text).unwrap();
    let mut vault = Vault::open(&path, "master", FAST).unwrap();
    vault.save_item(draft("note", "Another", &[])).unwrap();

    let plain = Vault::open(&path, "master", FAST)
        .unwrap()
        .plain_for_tests()
        .unwrap();
    for kept in [
        "from_the_future = \"kept\"",
        "kind = \"passkey\"",
        "shiny = 3",
        "2026-01-02T03:04:05",
        "blob = \"abc\"",
    ] {
        assert!(plain.contains(kept), "lost {kept}: {plain}");
    }
}

#[cfg(unix)]
#[test]
fn the_vault_file_is_readable_by_its_owner_only() {
    use std::os::unix::fs::PermissionsExt as _;
    let (_dir, path) = temp();
    let mut vault = Vault::create(&path, "master", FAST).unwrap();
    vault.save_item(draft("note", "n", &[])).unwrap();
    for file in [path.clone(), Vault::backup_path(&path)] {
        assert_eq!(
            std::fs::metadata(file).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn custom_fields_must_have_distinct_names() {
    let (_dir, path) = temp();
    let mut vault = Vault::create(&path, "master", FAST).unwrap();
    let mut item = draft("note", "n", &[]);
    let field = |value: &str| CustomDraft {
        name: "pin".into(),
        value: Some(value.into()),
        secret: true,
    };
    item.custom = vec![field("1"), field("2")];
    assert!(matches!(
        vault.save_item(item),
        Err(VaultError::DuplicateField)
    ));
    assert!(vault.search("").is_empty());
}

#[test]
fn an_edit_of_an_item_that_changed_since_it_was_loaded_is_refused() {
    let (_dir, path) = temp();
    let mut vault = Vault::create(&path, "master", FAST).unwrap();
    let id = vault.save_item(draft("note", "n", &[])).unwrap();
    let loaded = vault.item(id).unwrap().modified;
    let mut first = draft("note", "first", &[]);
    first.id = Some(id);
    first.expected_modified = Some(loaded);
    vault.save_item(first.clone()).unwrap();

    first.title = "second".into();
    assert!(matches!(
        vault.save_item(first),
        Err(VaultError::ItemChanged)
    ));
    assert_eq!(vault.item(id).unwrap().title, "first");
}

#[cfg(unix)]
#[test]
fn a_symlinked_vault_is_written_through_the_link() {
    let (dir, target) = temp();
    drop(Vault::create(&target, "master", FAST).unwrap());
    let link = dir.path().join("link.age");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let mut vault = Vault::open(&link, "master", FAST).unwrap();
    vault.save_item(draft("note", "n", &[])).unwrap();

    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        Vault::open(&target, "master", FAST)
            .unwrap()
            .search("")
            .len(),
        1
    );
}

#[cfg(unix)]
#[test]
fn a_lock_file_that_is_a_link_is_refused() {
    let (dir, path) = temp();
    let mut vault = Vault::create(&path, "master", FAST).unwrap();
    let elsewhere = dir.path().join("elsewhere");
    let mut lock = vault.path().as_os_str().to_owned();
    lock.push(".lock");
    std::os::unix::fs::symlink(&elsewhere, lock).unwrap();
    assert!(matches!(
        vault.save_item(draft("note", "n", &[])),
        Err(VaultError::Io(_))
    ));
    assert!(!elsewhere.exists());
}
