//! Known-answer vectors from cryptolib's `v2` tests and `MasterkeyFileAccessTest`.

#![allow(clippy::unwrap_used)]

use data_encoding::BASE64;
use fm_vfs_vault::VaultError;
use fm_vfs_vault::content::{self, FileKey};
use fm_vfs_vault::keys::{
    MasterKeys, MasterkeyFile, ScryptCost, sign_vault_config, verify_vault_config,
};
use fm_vfs_vault::names;

fn zero_keys() -> MasterKeys {
    MasterKeys::from_raw(&[0; 64])
}

#[test]
fn a_masterkey_file_matches_the_reference_writer() {
    let file = MasterkeyFile::seal_with(&zero_keys(), "asd", &[0; 8], ScryptCost { n: 2, r: 8 }, 3)
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&file.to_json()).unwrap();
    let wrapped = "mM+qoQ+o0qvPTiDAZYt+flaC3WbpNAx1sTXaUzxwpy0M9Ctj6Tih/Q==";
    assert_eq!(json["primaryMasterKey"], wrapped);
    assert_eq!(json["hmacMasterKey"], wrapped);
    assert_eq!(
        json["versionMac"],
        "iUmRRHITuyJsJbVNqGNw+82YQ4A3Rma7j/y1v0DCVLA="
    );

    let parsed = MasterkeyFile::parse(&file.to_json()).unwrap();
    assert_eq!(parsed.unlock("asd").unwrap().raw(), zero_keys().raw());
    assert_eq!(
        parsed.unlock("asx").err(),
        Some(VaultError::WrongPassphrase)
    );
}

#[test]
fn a_file_header_matches_the_reference_writer() {
    let header = content::encrypt_header(&zero_keys(), &[0; 12], &FileKey::from_bytes([0; 32]));
    let expected = "AAAAAAAAAAAAAAAAMVi/wrKflJEHTsXTuvOdGHJgA8o3pip00aL1jnUGNY7dSrEoTUrhey+maVG6P0F2RBmZR74SjU0=";
    assert_eq!(BASE64.encode(&header), expected);

    let opened = content::decrypt_header(&zero_keys(), &header).unwrap();
    assert_eq!(opened.nonce, [0; 12]);
    let mut tampered = header;
    tampered[67] ^= 1;
    assert!(content::decrypt_header(&zero_keys(), &tampered).is_err());
}

#[test]
fn a_content_chunk_matches_the_reference_writer() {
    let key = FileKey::from_bytes([0; 32]);
    let sealed = content::encrypt_chunk(&key, &[0x33; 12], 0, &[0; 12], b"hello world");
    assert_eq!(
        BASE64.encode(&sealed),
        "MzMzMzMzMzMzMzMzbYvL7CusRmzk70Kn1QxFA5WQg/hgKeba4bln"
    );
    let plain = content::decrypt_chunk(&key, 0, &[0; 12], &sealed).unwrap();
    assert_eq!(plain, b"hello world");
    // A chunk cannot be moved to another position or file.
    assert!(content::decrypt_chunk(&key, 1, &[0; 12], &sealed).is_err());
    assert!(content::decrypt_chunk(&key, 0, &[1; 12], &sealed).is_err());
}

#[test]
fn a_whole_file_matches_the_reference_writer() {
    let key = FileKey::from_bytes([0x77; 32]);
    let mut file = content::encrypt_header(&zero_keys(), &[0x55; 12], &key).to_vec();
    file.extend(content::encrypt_chunk(
        &key,
        &[0x55; 12],
        0,
        &[0x55; 12],
        b"hello world",
    ));
    assert_eq!(
        BASE64.encode(&file),
        "VVVVVVVVVVVVVVVVC+/OFHHE8UvKYTOPlrMO5rCRLAI7/zk8Hjoisja03+yi9ugeeMz1evZhxDExrawl93vf9DKQPx5VVVVVVVVVVVVVVVVSxe6Nf7RO8orsVTzHAmXlNSy1oJpDrg9coV0="
    );
}

#[test]
fn cleartext_sizes_follow_from_ciphertext_sizes() {
    assert_eq!(content::cleartext_size(68), Some(0));
    assert_eq!(content::cleartext_size(96), Some(0));
    assert_eq!(content::cleartext_size(68 + 28 + 5), Some(5));
    assert_eq!(content::cleartext_size(68 + 32_796), Some(32_768));
    assert_eq!(content::cleartext_size(68 + 32_796 + 28), Some(32_768));
    assert_eq!(content::cleartext_size(67), None);
    assert_eq!(content::cleartext_size(68 + 12), None);
}

#[test]
fn a_vault_config_is_only_trusted_with_a_valid_signature() {
    let keys = MasterKeys::generate().unwrap();
    let token = sign_vault_config(&keys, "an-id");
    let config = verify_vault_config(&keys, &token).unwrap();
    assert_eq!(config.shortening_threshold, 220);

    let other = MasterKeys::generate().unwrap();
    assert!(verify_vault_config(&other, &token).is_err());
    let unsigned = format!("{}.", token.rsplit_once('.').unwrap().0);
    assert!(verify_vault_config(&keys, &unsigned).is_err());
}

#[test]
fn names_are_tied_to_their_directory() {
    let keys = MasterKeys::generate().unwrap();
    let name = names::encrypt(&keys, "", "Ré sumé.pdf");
    assert!(name.ends_with(".c9r"));
    assert_eq!(names::decrypt(&keys, "", &name).unwrap(), "Ré sumé.pdf");
    assert!(names::decrypt(&keys, "other-dir", &name).is_err());
    // Composed and decomposed spellings are one name.
    assert_eq!(
        names::encrypt(&keys, "", "e\u{301}"),
        names::encrypt(&keys, "", "\u{e9}")
    );

    let path = names::directory_path(&keys, "");
    assert_eq!((path.0.len(), path.1.len()), (2, 30));
}

#[test]
fn a_recovery_key_restores_the_masterkeys() {
    let keys = MasterKeys::generate().unwrap();
    let written = keys.recovery_key();
    let typed = written.to_lowercase().replace('-', " ");
    assert_eq!(
        MasterKeys::from_recovery_key(&typed).unwrap().raw(),
        keys.raw()
    );
    let mut wrong = written.to_string();
    let first = if wrong.starts_with('A') { "B" } else { "A" };
    wrong.replace_range(0..1, first);
    assert_eq!(
        MasterKeys::from_recovery_key(&wrong).err(),
        Some(VaultError::WrongRecoveryKey)
    );
}
