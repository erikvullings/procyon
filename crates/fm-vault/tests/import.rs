//! Reading other programs' exports (task 0558). All data here is made up.
#![allow(clippy::unwrap_used, missing_docs)]

use base64::Engine as _;
use fm_vault::parse_import;
use fm_vault::{ImportFormat, ImportRejection, ImportStatus, Vault, VaultError, WorkFactor};

const FAST: WorkFactor = WorkFactor::INSECURE_FOR_TESTS;
const SECRET: &str = "JBSWY3DPEHPK3PXP";

fn vault() -> (tempfile::TempDir, Vault) {
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::create(dir.path().join("v.age"), "pw", FAST).unwrap();
    (dir, vault)
}

#[test]
fn chrome_csv_becomes_websites_and_rows_without_a_password_are_rejected() {
    let file = parse_import(
        "\u{feff}name,url,username,password,note\r\n\
         Example,https://example.com/,ann,\"pa,ss\"\"word\",\"two\nlines\"\r\n\
         Empty,https://empty.example/,bob,,\r\n",
    )
    .unwrap();
    assert_eq!(file.format, ImportFormat::Csv);
    let [item] = file.items.as_slice() else {
        panic!("one item")
    };
    assert_eq!(
        (item.kind.as_str(), item.title.as_str()),
        ("website", "Example")
    );
    assert_eq!(item.field("password"), Some("pa,ss\"word"));
    assert_eq!(item.field("urls"), Some("https://example.com/"));
    assert_eq!(item.notes, "two\nlines");
    assert_eq!(file.rejected.len(), 1);
    assert_eq!(file.rejected[0].row, 3);
    assert_eq!(file.rejected[0].reason, ImportRejection::NoSecret);
}

#[test]
fn firefox_and_apple_headers_are_understood() {
    let firefox = parse_import(
        "\"url\",\"username\",\"password\",\"httpRealm\",\"formActionOrigin\",\"guid\"\n\
         \"https://example.org\",\"ann\",\"pw1\",,\"https://example.org\",\"{1}\"\n",
    )
    .unwrap();
    assert_eq!(firefox.items[0].title, "example.org");

    let apple = parse_import(&format!(
        "Title,URL,Username,Password,Notes,OTPAuth\n\
         Shop,https://shop.example,ann,pw,hello,otpauth://totp/Shop:ann?secret={SECRET}&issuer=Shop\n"
    ))
    .unwrap();
    assert_eq!(apple.items[0].totp.as_ref().unwrap().issuer, "Shop");
}

#[test]
fn git_credentials_become_logins() {
    let file = parse_import("https://ann:t%40ken@git.example:8443\nnot a url\n").unwrap();
    assert_eq!(file.format, ImportFormat::GitCredentials);
    let item = &file.items[0];
    assert_eq!(item.kind, "computer");
    assert_eq!(item.field("host"), Some("git.example:8443"));
    assert_eq!(item.field("username"), Some("ann"));
    assert_eq!(item.field("password"), Some("t@ken"));
    assert_eq!(item.field("protocol"), Some("https"));
    assert_eq!(file.rejected[0].row, 2);
}

#[test]
fn otpauth_lines_become_authenticator_codes() {
    let file = parse_import(&format!(
        "otpauth://totp/Ex:ann?secret={SECRET}\notpauth://hotp/x?secret={SECRET}&counter=1\n"
    ))
    .unwrap();
    assert_eq!(file.format, ImportFormat::Otpauth);
    assert_eq!(file.items[0].title, "Ex");
    assert_eq!(file.rejected[0].reason, ImportRejection::Unsupported);
}

#[test]
fn aegis_and_2fas_plain_exports_are_read() {
    let aegis = parse_import(&format!(
        r#"{{"version":1,"header":{{"slots":null,"params":null}},"db":{{"version":3,"entries":[
        {{"type":"totp","name":"ann","issuer":"Ex","note":"n",
          "info":{{"secret":"{SECRET}","algo":"SHA256","digits":8,"period":60}}}},
        {{"type":"steam","name":"s","issuer":"Steam","info":{{"secret":"{SECRET}"}}}}]}}}}"#
    ))
    .unwrap();
    assert_eq!(aegis.format, ImportFormat::Aegis);
    let totp = aegis.items[0].totp.as_ref().unwrap();
    assert_eq!((totp.digits, totp.period), (8, 60));
    assert_eq!(aegis.rejected[0].reason, ImportRejection::Unsupported);

    let twofas = parse_import(&format!(
        r#"{{"schemaVersion":4,"services":[{{"name":"Ex","secret":"{SECRET}",
        "otp":{{"account":"ann","digits":6,"period":30,"algorithm":"SHA1","tokenType":"TOTP"}}}}]}}"#
    ))
    .unwrap();
    assert_eq!(twofas.format, ImportFormat::TwoFas);
    assert_eq!(twofas.items[0].totp.as_ref().unwrap().account, "ann");
}

#[test]
fn encrypted_exports_are_refused() {
    for text in [
        r#"{"version":1,"header":{"slots":[{}],"params":{}},"db":"AAAA"}"#,
        r#"{"schemaVersion":4,"services":[],"servicesEncrypted":"x","reference":"y"}"#,
    ] {
        assert!(matches!(
            parse_import(text),
            Err(VaultError::EncryptedImport)
        ));
    }
    assert!(matches!(
        parse_import("just some text"),
        Err(VaultError::UnknownImport)
    ));
}

#[test]
fn google_authenticator_migration_links_are_read() {
    // Payload { otp_parameters: [{ secret: "Hello", name: "ann", issuer: "Ex",
    //   algorithm: SHA1, digits: SIX, type: TOTP }] }
    let parameters: Vec<u8> = [
        &[0x0a, 5][..],
        b"Hello",
        &[0x12, 3],
        b"ann",
        &[0x1a, 2],
        b"Ex",
        &[0x20, 1, 0x28, 1, 0x30, 2],
    ]
    .concat();
    let mut payload = vec![0x0a, u8::try_from(parameters.len()).unwrap()];
    payload.extend(parameters);
    let data = base64::engine::general_purpose::STANDARD.encode(payload);
    let data = data
        .replace('+', "%2B")
        .replace('/', "%2F")
        .replace('=', "%3D");
    let file = parse_import(&format!("otpauth-migration://offline?data={data}")).unwrap();
    assert_eq!(file.format, ImportFormat::GoogleAuthenticator);
    let totp = file.items[0].totp.as_ref().unwrap();
    assert_eq!(totp.secret, "JBSWY3DP");
    assert_eq!((totp.issuer.as_str(), totp.account.as_str()), ("Ex", "ann"));
}

#[test]
fn importing_twice_adds_nothing_and_a_different_password_is_not_merged() {
    let (_dir, mut vault) = vault();
    let csv = "url,username,password\nhttps://example.com,ann,one\nhttps://example.com,ann,one\n";
    let first = parse_import(csv).unwrap();
    assert_eq!(
        vault.import_status(&first.items),
        [ImportStatus::New, ImportStatus::Duplicate]
    );
    assert_eq!(vault.import(first.items).unwrap(), 1);
    assert_eq!(vault.import(parse_import(csv).unwrap().items).unwrap(), 0);

    let changed = parse_import("url,username,password\nhttps://example.com/,ann,two\n").unwrap();
    assert_eq!(vault.import_status(&changed.items), [ImportStatus::Differs]);
    assert_eq!(vault.import(changed.items).unwrap(), 1);
    assert_eq!(vault.search("").len(), 2);
}

#[test]
fn a_login_without_an_address_is_not_added_twice() {
    let (_dir, mut vault) = vault();
    let csv = "name,url,username,password\nRouter,,admin,pw\n";
    assert_eq!(vault.import(parse_import(csv).unwrap().items).unwrap(), 1);
    assert_eq!(vault.import(parse_import(csv).unwrap().items).unwrap(), 0);
}

#[test]
fn a_git_file_is_recognised_even_when_its_first_line_has_no_password() {
    let file = parse_import("https://ann@git.example\nhttps://bob:pw@git.example\n").unwrap();
    assert_eq!(file.format, ImportFormat::GitCredentials);
    assert_eq!(file.items.len(), 1);
    assert_eq!(file.rejected[0].reason, ImportRejection::NoSecret);
}

#[test]
fn a_save_that_would_be_too_large_to_open_again_writes_nothing() {
    let (dir, mut vault) = vault();
    let path = dir.path().join("v.age");
    let before = std::fs::read(&path).unwrap();
    let csv = format!(
        "url,username,password,note\nhttps://a.example,ann,pw,{}\n",
        "x".repeat(17 * 1024 * 1024)
    );
    let items = parse_import(&csv).unwrap().items;

    assert!(matches!(vault.import(items), Err(VaultError::TooLarge)));

    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert!(vault.search("").is_empty());
}

#[test]
fn an_entry_with_other_notes_is_not_taken_for_a_duplicate() {
    let (_dir, mut vault) = vault();
    let with = |note: &str| {
        parse_import(&format!(
            "url,username,password,note\nhttps://a.example,ann,pw,{note}\n"
        ))
        .unwrap()
        .items
    };
    vault.import(with("")).unwrap();
    assert_eq!(vault.import_status(&with("")), [ImportStatus::Duplicate]);
    assert_eq!(vault.import_status(&with("pin 1")), [ImportStatus::Differs]);
    vault.import(with("pin 1")).unwrap();
    assert_eq!(
        vault.import_status(&with("pin 1")),
        [ImportStatus::Duplicate]
    );
    assert_eq!(vault.import_status(&with("")), [ImportStatus::Duplicate]);
}
