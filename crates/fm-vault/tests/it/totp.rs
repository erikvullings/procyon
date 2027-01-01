//! RFC 6238 test vectors, `otpauth://` parsing and the password generator.
#![allow(clippy::unwrap_used, missing_docs)]

use fm_vault::{PasswordOptions, Totp, VaultError, generate_password};

// Base32 of the RFC 6238 appendix B seeds.
const SHA1: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
const SHA256: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZA";
const SHA512: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNA";

#[test]
fn matches_the_rfc_6238_vectors() {
    let vectors = [
        (
            "SHA1",
            SHA1,
            [
                (59, "94287082"),
                (1_111_111_109, "07081804"),
                (20_000_000_000, "65353130"),
            ],
        ),
        (
            "SHA256",
            SHA256,
            [
                (59, "46119246"),
                (1_111_111_109, "68084774"),
                (20_000_000_000, "77737706"),
            ],
        ),
        (
            "SHA512",
            SHA512,
            [
                (59, "90693936"),
                (1_111_111_109, "25091201"),
                (20_000_000_000, "47863826"),
            ],
        ),
    ];
    for (algorithm, secret, cases) in vectors {
        let totp = Totp::parse(&format!(
            "otpauth://totp/x?secret={secret}&algorithm={algorithm}&digits=8"
        ))
        .unwrap();
        for (time, code) in cases {
            assert_eq!(
                totp.code_at(time).unwrap().code,
                code,
                "{algorithm} at {time}"
            );
        }
    }
}

#[test]
fn reports_the_seconds_left_in_the_period() {
    let totp = Totp::parse(SHA1).unwrap();
    assert_eq!(totp.code_at(59).unwrap().remaining_seconds, 1);
    assert_eq!(totp.code_at(60).unwrap().remaining_seconds, 30);
}

#[test]
fn reads_an_otpauth_uri_and_a_typed_secret() {
    let totp = Totp::parse(
        "otpauth://totp/ACME%20Co:ann%40x.org?secret=JBSWY3DPEHPK3PXP&issuer=ACME%20Co&period=60",
    )
    .unwrap();
    assert_eq!(
        (totp.issuer.as_str(), totp.account.as_str()),
        ("ACME Co", "ann@x.org")
    );
    assert_eq!((totp.digits, totp.period), (6, 60));
    assert_eq!(
        Totp::parse("jbsw y3dp-ehpk 3pxp").unwrap().secret,
        "JBSWY3DPEHPK3PXP"
    );
}

#[test]
fn refuses_what_is_not_a_usable_code() {
    for bad in [
        "",
        "not base32 !",
        "otpauth://hotp/x?secret=JBSWY3DP&counter=1",
        "otpauth://totp/x",
        "otpauth://totp/x?secret=JBSWY3DP&digits=99",
        "otpauth://totp/x?secret=JBSWY3DP&period=0",
        "otpauth://totp/x?secret=JBSWY3DP&algorithm=MD5",
    ] {
        assert!(
            matches!(Totp::parse(bad), Err(VaultError::InvalidTotp)),
            "{bad}"
        );
    }
}

#[test]
fn generates_passwords_with_every_chosen_class() {
    let options = PasswordOptions {
        length: 12,
        lowercase: true,
        uppercase: true,
        digits: true,
        symbols: true,
        avoid_look_alikes: false,
    };
    for _ in 0..50 {
        let password = generate_password(&options).unwrap();
        assert_eq!(password.chars().count(), 12);
        assert!(password.chars().any(|c| c.is_ascii_lowercase()));
        assert!(password.chars().any(|c| c.is_ascii_uppercase()));
        assert!(password.chars().any(|c| c.is_ascii_digit()));
        assert!(password.chars().any(|c| c.is_ascii_punctuation()));
    }
    let digits = PasswordOptions {
        length: 6,
        lowercase: false,
        uppercase: false,
        digits: true,
        symbols: false,
        avoid_look_alikes: false,
    };
    assert!(
        generate_password(&digits)
            .unwrap()
            .chars()
            .all(|c| c.is_ascii_digit())
    );
}

#[test]
fn leaves_out_look_alike_characters_when_asked() {
    let options = PasswordOptions {
        length: 256,
        lowercase: true,
        uppercase: true,
        digits: true,
        symbols: true,
        avoid_look_alikes: true,
    };
    for _ in 0..20 {
        let password = generate_password(&options).unwrap();
        assert!(
            !password.contains(['0', 'O', 'o', '1', 'l', 'I']),
            "{password}"
        );
    }
}

#[test]
fn refuses_impossible_password_options() {
    let none = PasswordOptions {
        length: 12,
        lowercase: false,
        uppercase: false,
        digits: false,
        symbols: false,
        avoid_look_alikes: false,
    };
    let short = PasswordOptions {
        length: 2,
        lowercase: true,
        uppercase: true,
        digits: true,
        symbols: true,
        avoid_look_alikes: false,
    };
    let long = PasswordOptions {
        length: 100_000,
        ..short
    };
    for options in [none, short, long] {
        assert!(matches!(
            generate_password(&options),
            Err(VaultError::InvalidPasswordOptions)
        ));
    }
}
