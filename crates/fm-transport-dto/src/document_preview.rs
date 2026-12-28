//! Read-only previews of document-like files: fonts and certificates (task 0520).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::LocationDto;

/// Asks for the names and coverage of a font file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReadFontInfoRequestDto {
    /// A TrueType, OpenType, WOFF or WOFF2 file.
    pub location: LocationDto,
}

/// What a font specimen shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FontInfoDto {
    /// Family name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    /// Style name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    /// Full name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_name: Option<String>,
    /// Version string.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The first mapped characters, in order, for the glyph grid.
    pub codepoints: Vec<u32>,
    /// How many characters the font maps in all.
    pub codepoint_count: u32,
}

/// Asks for the public parts of a certificate file.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReadCertificatesRequestDto {
    /// A PEM, DER or PKCS#12 file.
    pub location: LocationDto,
    /// Opens a PKCS#12 archive. Used for this request only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
}

/// Never prints the password.
impl std::fmt::Debug for ReadCertificatesRequestDto {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ReadCertificatesRequestDto")
            .field("location", &self.location)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

/// Whether a certificate file still needs its password.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum CertificatePasswordDto {
    /// The certificates are included.
    NotNeeded,
    /// A password has to be given.
    Required,
    /// The given password did not open the file.
    Rejected,
}

/// The public facts of one certificate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CertificateDto {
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
    /// Public key type.
    pub key_algorithm: String,
    /// Public key size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_bits: Option<u32>,
    /// Signature algorithm.
    pub signature_algorithm: String,
    /// SHA-256 fingerprint, as colon-separated hex.
    pub sha256: String,
    /// Whether it may sign certificates.
    pub is_ca: bool,
    /// Whether issuer and subject are the same.
    pub self_issued: bool,
}

/// The certificates of a file. Private keys are never included.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CertificateFileDto {
    /// The certificates, in file order.
    pub certificates: Vec<CertificateDto>,
    /// Whether the file also holds a private key.
    pub has_private_key: bool,
    /// Whether a password is still needed.
    pub password: CertificatePasswordDto,
    /// Whether certificates beyond the cap were left out.
    pub truncated: bool,
}
