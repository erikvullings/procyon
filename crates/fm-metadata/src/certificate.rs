//! The public parts of certificate files, for their preview (task 0520).
//!
//! Reads PEM, DER and PKCS#12 (`.p12`/`.pfx`). Private keys are never returned: a PEM block
//! that holds one is not even decoded, and the keys of a PKCS#12 archive are dropped unread. The
//! input is untrusted: the certificate count and names are capped, and `p12-keystore` bounds the
//! key derivation a file may ask for.

use base64::Engine as _;
use p12_keystore::error::Error as P12Error;
use p12_keystore::{Pkcs12Archive, Pkcs12Limits};
use sha2::{Digest, Sha256};
use x509_parser::extensions::GeneralName;
use x509_parser::prelude::{FromDer, X509Certificate};
use x509_parser::public_key::PublicKey;

const MAX_CERTIFICATES: usize = 64;
const MAX_NAMES: usize = 256;
const MAX_TEXT_CHARS: usize = 1024;
/// About a second of key derivation at worst.
const MAX_KDF_COST: u64 = 3_000_000;

/// The public facts of one certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertificateInfo {
    /// Subject distinguished name.
    pub subject: String,
    /// Issuer distinguished name.
    pub issuer: String,
    /// Serial number in hex.
    pub serial: String,
    /// Start of validity, in seconds since the Unix epoch.
    pub not_before: i64,
    /// End of validity, in seconds since the Unix epoch.
    pub not_after: i64,
    /// Subject alternative names, such as `DNS:example.com`.
    pub subject_alt_names: Vec<String>,
    /// Public key type, such as `RSA` or `EC P-256`.
    pub key_algorithm: String,
    /// Public key size.
    pub key_bits: Option<u32>,
    /// Signature algorithm.
    pub signature_algorithm: String,
    /// SHA-256 fingerprint of the DER form, as colon-separated hex.
    pub sha256: String,
    /// Whether it may sign certificates.
    pub is_ca: bool,
    /// Whether issuer and subject are the same.
    pub self_issued: bool,
}

/// Whether a file needs a password before its certificates can be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CertificatePassword {
    /// The certificates are shown.
    #[default]
    NotNeeded,
    /// A password has to be given.
    Required,
    /// The given password did not open the file.
    Rejected,
}

/// What a certificate file holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CertificateFile {
    /// The certificates, in file order.
    pub certificates: Vec<CertificateInfo>,
    /// Whether the file also holds a private key (which is never shown).
    pub has_private_key: bool,
    /// Whether a password is still needed.
    pub password: CertificatePassword,
    /// Whether certificates beyond the cap were left out.
    pub truncated: bool,
}

/// Why a file could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CertificateError {
    /// Not a certificate file, or a damaged one.
    #[error("the file is not a readable certificate")]
    Invalid,
    /// A PKCS#12 archive using an algorithm or cost that is not accepted.
    #[error("the file uses encryption that is not supported")]
    Unsupported,
}

/// Reads the certificates of a PEM, DER or PKCS#12 file.
pub fn read_certificates(
    data: &[u8],
    password: Option<&str>,
) -> Result<CertificateFile, CertificateError> {
    if data.windows(11).any(|window| window == b"-----BEGIN ") {
        read_pem(data)
    } else if is_pkcs12(data) {
        read_pkcs12(data, password)
    } else {
        let mut file = CertificateFile::default();
        push(&mut file, data)?;
        Ok(file)
    }
}

/// A PKCS#12 archive is a sequence that starts with the version number 3; a certificate starts
/// with another sequence.
fn is_pkcs12(data: &[u8]) -> bool {
    let header = match data {
        [0x30, length, ..] if *length >= 0x80 => 2 + usize::from(length & 0x7f),
        [0x30, ..] => 2,
        _ => return false,
    };
    data.get(header..header + 3) == Some(&[0x02, 0x01, 0x03])
}

fn read_pem(data: &[u8]) -> Result<CertificateFile, CertificateError> {
    let text = String::from_utf8_lossy(data);
    let mut file = CertificateFile::default();
    // The base64 of the certificate block being read; other blocks are skipped unread.
    let mut block: Option<String> = None;
    // A byte order mark, also one amid concatenated files, would hide a `BEGIN` line.
    for line in text
        .lines()
        .map(|line| line.trim_start_matches('\u{feff}').trim())
    {
        if let Some(label) = line.strip_prefix("-----BEGIN ") {
            let label = label.trim_end_matches('-');
            file.has_private_key |= label.contains("PRIVATE KEY");
            block = matches!(label, "CERTIFICATE" | "X509 CERTIFICATE").then(String::new);
        } else if line.starts_with("-----END ") {
            if let Some(encoded) = block.take() {
                let der = base64::engine::general_purpose::STANDARD
                    .decode(encoded)
                    .map_err(|_| CertificateError::Invalid)?;
                push(&mut file, &der)?;
            }
        } else if let Some(encoded) = block.as_mut() {
            encoded.push_str(line);
        }
    }
    Ok(file)
}

fn read_pkcs12(data: &[u8], password: Option<&str>) -> Result<CertificateFile, CertificateError> {
    let limits = Pkcs12Limits::default().max_kdf_cost(MAX_KDF_COST);
    let given = password.unwrap_or_default();
    match Pkcs12Archive::from_pkcs12_with_limits(data, given, &limits) {
        Ok(archive) => {
            let mut file = CertificateFile {
                has_private_key: !archive.keys.is_empty(),
                ..CertificateFile::default()
            };
            for bag in archive.certs {
                push(&mut file, bag.cert.as_der())?;
            }
            Ok(file)
        }
        Err(
            P12Error::UnsupportedContentType
            | P12Error::UnsupportedCertificateType
            | P12Error::UnsupportedEncryptionScheme
            | P12Error::UnsupportedMacAlgorithm
            | P12Error::InvalidParameters,
        ) => Err(CertificateError::Unsupported),
        Err(P12Error::InvalidVersion) => Err(CertificateError::Invalid),
        // A wrong password shows up as a failed MAC, padding or decoding.
        Err(_) => Ok(CertificateFile {
            password: if password.is_some() {
                CertificatePassword::Rejected
            } else {
                CertificatePassword::Required
            },
            ..CertificateFile::default()
        }),
    }
}

fn push(file: &mut CertificateFile, der: &[u8]) -> Result<(), CertificateError> {
    if file.certificates.len() >= MAX_CERTIFICATES {
        file.truncated = true;
        return Ok(());
    }
    let (_, certificate) = X509Certificate::from_der(der).map_err(|_| CertificateError::Invalid)?;
    file.certificates.push(describe(&certificate, der));
    Ok(())
}

fn capped(text: String) -> String {
    match text.char_indices().nth(MAX_TEXT_CHARS) {
        Some((end, _)) => text[..end].to_owned(),
        None => text,
    }
}

fn colon_hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

fn describe(certificate: &X509Certificate<'_>, der: &[u8]) -> CertificateInfo {
    let subject_alt_names = certificate
        .subject_alternative_name()
        .ok()
        .flatten()
        .map(|extension| {
            extension
                .value
                .general_names
                .iter()
                .take(MAX_NAMES)
                .map(|name| capped(general_name(name)))
                .collect()
        })
        .unwrap_or_default();
    let (key_algorithm, key_bits) = public_key(certificate);
    CertificateInfo {
        subject: capped(certificate.subject().to_string()),
        issuer: capped(certificate.issuer().to_string()),
        serial: capped(colon_hex(certificate.raw_serial())),
        not_before: certificate.validity().not_before.timestamp(),
        not_after: certificate.validity().not_after.timestamp(),
        subject_alt_names,
        key_algorithm,
        key_bits,
        signature_algorithm: signature_name(
            &certificate.signature_algorithm.algorithm.to_id_string(),
        ),
        sha256: colon_hex(&Sha256::digest(der)),
        is_ca: certificate.is_ca(),
        self_issued: certificate.subject().as_raw() == certificate.issuer().as_raw(),
    }
}

fn general_name(name: &GeneralName<'_>) -> String {
    match name {
        GeneralName::DNSName(value) => format!("DNS:{value}"),
        GeneralName::RFC822Name(value) => format!("email:{value}"),
        GeneralName::URI(value) => format!("URI:{value}"),
        GeneralName::DirectoryName(value) => format!("DirName:{value}"),
        GeneralName::IPAddress(bytes) => {
            if let Ok(v4) = <[u8; 4]>::try_from(*bytes) {
                format!("IP:{}", std::net::Ipv4Addr::from(v4))
            } else if let Ok(v6) = <[u8; 16]>::try_from(*bytes) {
                format!("IP:{}", std::net::Ipv6Addr::from(v6))
            } else {
                format!("IP:{}", colon_hex(bytes))
            }
        }
        other => format!("{other:?}"),
    }
}

fn public_key(certificate: &X509Certificate<'_>) -> (String, Option<u32>) {
    let info = certificate.public_key();
    let algorithm = info.algorithm.algorithm.to_id_string();
    let size = |bits: usize| u32::try_from(bits).ok().filter(|bits| *bits > 0);
    match info.parsed() {
        Ok(PublicKey::RSA(key)) => ("RSA".to_owned(), size(key.key_size())),
        Ok(PublicKey::EC(point)) => {
            let curve = info
                .algorithm
                .parameters
                .as_ref()
                .and_then(|parameters| parameters.as_oid().ok())
                .map(|oid| oid.to_id_string());
            match curve.as_deref() {
                Some("1.2.840.10045.3.1.7") => ("EC P-256".to_owned(), Some(256)),
                Some("1.3.132.0.34") => ("EC P-384".to_owned(), Some(384)),
                Some("1.3.132.0.35") => ("EC P-521".to_owned(), Some(521)),
                _ => ("EC".to_owned(), size(point.key_size())),
            }
        }
        _ => match algorithm.as_str() {
            "1.3.101.112" => ("Ed25519".to_owned(), Some(256)),
            "1.3.101.113" => ("Ed448".to_owned(), Some(456)),
            _ => (algorithm, None),
        },
    }
}

fn signature_name(oid: &str) -> String {
    match oid {
        "1.2.840.113549.1.1.5" => "SHA-1 with RSA",
        "1.2.840.113549.1.1.10" => "RSA-PSS",
        "1.2.840.113549.1.1.11" => "SHA-256 with RSA",
        "1.2.840.113549.1.1.12" => "SHA-384 with RSA",
        "1.2.840.113549.1.1.13" => "SHA-512 with RSA",
        "1.2.840.10045.4.3.2" => "ECDSA with SHA-256",
        "1.2.840.10045.4.3.3" => "ECDSA with SHA-384",
        "1.2.840.10045.4.3.4" => "ECDSA with SHA-512",
        "1.3.101.112" => "Ed25519",
        "1.3.101.113" => "Ed448",
        other => other,
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEAF_PEM: &[u8] = include_bytes!("fixtures/leaf.pem");
    const LEAF_DER: &[u8] = include_bytes!("fixtures/leaf.der");
    const EC_PEM: &[u8] = include_bytes!("fixtures/ec.pem");
    const BUNDLE: &[u8] = include_bytes!("fixtures/bundle.p12");
    const PASSWORD: &str = "fixture-password";
    const FINGERPRINT: &str = "77:85:DA:67:0F:4C:AB:A2:91:5F:91:20:11:2D:95:0E:\
                               55:A3:4D:26:DA:E2:9D:03:49:40:0C:56:92:7F:87:3C";

    #[test]
    fn reads_pem_and_der_alike() {
        let pem = read_certificates(LEAF_PEM, None).expect("pem");
        assert_eq!(read_certificates(LEAF_DER, None).expect("der"), pem);
        let leaf = &pem.certificates[0];
        assert_eq!(leaf.subject, "CN=specimen.example, O=Procyon Test");
        assert_eq!(leaf.serial, "12:34");
        assert_eq!(leaf.sha256, FINGERPRINT);
        assert_eq!(
            (leaf.key_algorithm.as_str(), leaf.key_bits),
            ("RSA", Some(2048))
        );
        assert_eq!(leaf.signature_algorithm, "SHA-256 with RSA");
        assert!(leaf.self_issued);
        assert!(leaf.not_before < leaf.not_after);
        assert_eq!(
            leaf.subject_alt_names,
            [
                "DNS:specimen.example",
                "DNS:www.specimen.example",
                "IP:127.0.0.1",
                "email:test@example.com"
            ]
        );
        assert!(!pem.has_private_key);
    }

    #[test]
    fn reads_elliptic_keys_and_chains() {
        let chain = [LEAF_PEM, EC_PEM].concat();
        let file = read_certificates(&chain, None).expect("chain");
        assert_eq!(file.certificates.len(), 2);
        assert_eq!(file.certificates[1].key_algorithm, "EC P-256");
    }

    #[test]
    fn a_private_key_is_reported_and_never_read() {
        // Not base64: decoding the block at all would fail.
        let key = b"-----BEGIN PRIVATE KEY-----\n!!secret!!\n-----END PRIVATE KEY-----\n";
        let file = read_certificates(&[key.as_slice(), LEAF_PEM].concat(), None).expect("pem");
        assert!(file.has_private_key);
        assert_eq!(file.certificates.len(), 1);
        assert!(!format!("{file:?}").contains("secret"));
        let only = read_certificates(key, None).expect("key only");
        assert!(only.has_private_key && only.certificates.is_empty());
    }

    #[test]
    fn a_byte_order_mark_does_not_hide_a_private_key() {
        let key = b"\xef\xbb\xbf-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n";
        let file = read_certificates(key, None).expect("key only");
        assert!(file.has_private_key);
    }

    #[test]
    fn a_pkcs12_asks_for_its_password_and_shows_certificates_only() {
        let locked = read_certificates(BUNDLE, None).expect("locked");
        assert_eq!(locked.password, CertificatePassword::Required);
        assert!(locked.certificates.is_empty());
        let wrong = read_certificates(BUNDLE, Some("nope")).expect("wrong");
        assert_eq!(wrong.password, CertificatePassword::Rejected);
        let open = read_certificates(BUNDLE, Some(PASSWORD)).expect("open");
        assert_eq!(open.password, CertificatePassword::NotNeeded);
        assert!(open.has_private_key);
        assert_eq!(open.certificates.len(), 2);
        assert_eq!(open.certificates[0].sha256, FINGERPRINT);
    }

    #[test]
    fn refuses_what_is_not_a_certificate() {
        for data in [&b""[..], b"hello", b"\x30\x03\x02\x01\x05"] {
            assert_eq!(
                read_certificates(data, None),
                Err(CertificateError::Invalid)
            );
        }
    }

    #[test]
    fn damaged_files_never_panic() {
        for (data, password) in [(LEAF_DER, None), (LEAF_PEM, None), (BUNDLE, Some(PASSWORD))] {
            for length in (0..data.len()).step_by(61) {
                let _ = read_certificates(&data[..length], password);
            }
            for index in (0..data.len()).step_by(61) {
                let mut damaged = data.to_vec();
                damaged[index] ^= 0xff;
                let _ = read_certificates(&damaged, password);
            }
        }
    }
}
