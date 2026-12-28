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

/// Asks for the headers, body and attachment list of an e-mail file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReadMailRequestDto {
    /// An `.eml` or `.msg` file.
    pub location: LocationDto,
}

/// An image the HTML body shows with `cid:`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MailInlineImageDto {
    /// The id after `cid:`.
    pub content_id: String,
    /// A `data:image/…;base64,` URI.
    pub data_uri: String,
}

/// One attached file. Its bytes are read through the `archive://` view of the message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MailAttachmentDto {
    /// A plain file name, as listed in the `archive://` view.
    pub name: String,
    /// The declared media type.
    pub content_type: String,
    /// Size in bytes.
    pub size: u64,
}

/// What a mail preview shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MailPreviewDto {
    /// Subject line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    /// Sender.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Recipients.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// Copied recipients.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cc: Option<String>,
    /// Sending time, in seconds since the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<i64>,
    /// Plain-text body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// HTML body as sent: untrusted, to be sanitised before it is shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    /// Images the body refers to.
    pub inline_images: Vec<MailInlineImageDto>,
    /// Attached files.
    pub attachments: Vec<MailAttachmentDto>,
    /// Whether parts or body text beyond the limits were left out.
    pub truncated: bool,
}

/// Asks what an executable or application package is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReadExecutableRequestDto {
    /// A PE, ELF or Mach-O file, an `.apk`, or an `.app` folder.
    pub location: LocationDto,
}

/// The fact a value states.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ExecutableFieldDto {
    /// Product or application name.
    Name,
    /// Bundle identifier or package name.
    Identifier,
    /// Version shown to people.
    Version,
    /// Build number or version code.
    Build,
    /// Publisher.
    Company,
    /// What the file says it is.
    Description,
    /// Copyright line.
    Copyright,
    /// Oldest system it runs on.
    MinimumSystem,
    /// System version it was built for.
    TargetSystem,
    /// Windows subsystem.
    Subsystem,
}

/// One named fact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExecutableFactDto {
    /// What is stated.
    pub field: ExecutableFieldDto,
    /// The value, as the file has it.
    pub value: String,
}

/// What a binary is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ExecutableKindDto {
    /// A program.
    Executable,
    /// A shared library or plug-in.
    Library,
    /// An object file.
    Object,
}

/// A section of a binary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExecutableSectionDto {
    /// Name.
    pub name: String,
    /// Size in bytes.
    pub size: u64,
}

/// One architecture's image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExecutableArchitectureDto {
    /// Processor name.
    pub name: String,
    /// 32 or 64.
    pub bits: u8,
    /// Entry point address in hex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    /// Whether a code signature is embedded. It is not verified.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signed: Option<bool>,
    /// Sections, in file order.
    pub sections: Vec<ExecutableSectionDto>,
}

/// What is known about an executable or package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExecutableInfoDto {
    /// Such as `PE32+` or `Android package`.
    pub format: String,
    /// What it is for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<ExecutableKindDto>,
    /// The images it holds.
    pub architectures: Vec<ExecutableArchitectureDto>,
    /// Version and identity facts.
    pub facts: Vec<ExecutableFactDto>,
    /// Whether a package is signed. It is not verified.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signed: Option<bool>,
}
