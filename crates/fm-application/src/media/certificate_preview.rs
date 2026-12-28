//! The public parts of a certificate file (task 0520).

use fm_domain::Location;
use fm_transport_dto::{
    CertificateDto, CertificateFileDto, CertificatePasswordDto, ReadCertificatesRequestDto,
};
use fm_vfs::ProviderRegistry;
use zeroize::Zeroizing;

use crate::error::ApplicationError;
use crate::media::thumbnails::read_whole_file_within;

/// Largest certificate file read.
const MAX_CERTIFICATE_BYTES: u64 = 4 * 1024 * 1024;

pub(crate) async fn read_certificates(
    providers: &ProviderRegistry,
    request: ReadCertificatesRequestDto,
) -> Result<CertificateFileDto, ApplicationError> {
    let password = request.password.map(Zeroizing::new);
    let location: Location = request.location.into();
    let bytes = read_whole_file_within(providers, &location, MAX_CERTIFICATE_BYTES).await?;
    let file = tokio::task::spawn_blocking(move || {
        fm_metadata::read_certificates(&bytes, password.as_ref().map(|secret| secret.as_str()))
    })
    .await
    .map_err(|_| ApplicationError::Internal)?
    .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
    Ok(CertificateFileDto {
        certificates: file.certificates.into_iter().map(certificate).collect(),
        has_private_key: file.has_private_key,
        password: match file.password {
            fm_metadata::CertificatePassword::NotNeeded => CertificatePasswordDto::NotNeeded,
            fm_metadata::CertificatePassword::Required => CertificatePasswordDto::Required,
            fm_metadata::CertificatePassword::Rejected => CertificatePasswordDto::Rejected,
        },
        truncated: file.truncated,
    })
}

fn certificate(info: fm_metadata::CertificateInfo) -> CertificateDto {
    CertificateDto {
        subject: info.subject,
        issuer: info.issuer,
        serial: info.serial,
        not_before: info.not_before,
        not_after: info.not_after,
        subject_alt_names: info.subject_alt_names,
        key_algorithm: info.key_algorithm,
        key_bits: info.key_bits,
        signature_algorithm: info.signature_algorithm,
        sha256: info.sha256,
        is_ca: info.is_ca,
        self_issued: info.self_issued,
    }
}

#[cfg(test)]
mod tests {
    use fm_vfs_local::LocalFileSystemProvider;

    use super::*;

    const BUNDLE: &[u8] = include_bytes!("../../../fm-metadata/src/fixtures/bundle.p12");

    async fn read(password: Option<&str>) -> CertificateFileDto {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("bundle.p12");
        std::fs::write(&path, BUNDLE).expect("write fixture");
        let mut providers = ProviderRegistry::new();
        providers.register(std::sync::Arc::new(LocalFileSystemProvider));
        let location = Location::from_native_path(&path).expect("location");
        read_certificates(
            &providers,
            ReadCertificatesRequestDto {
                location: location.into(),
                password: password.map(str::to_owned),
            },
        )
        .await
        .expect("certificates")
    }

    #[tokio::test]
    async fn preview_opens_a_pkcs12_only_with_its_password() {
        assert_eq!(read(None).await.password, CertificatePasswordDto::Required);
        let open = read(Some("fixture-password")).await;
        assert_eq!(open.certificates.len(), 2);
        assert!(open.has_private_key);
        let json = serde_json::to_string(&open).expect("json");
        assert!(!json.contains("fixture-password") && !json.contains("PRIVATE"));
    }

    #[test]
    fn the_request_never_prints_its_password() {
        let request = ReadCertificatesRequestDto {
            location: fm_transport_dto::LocationDto {
                provider_id: "file".to_owned(),
                uri: "file:///x".to_owned(),
            },
            password: Some("hunter2".to_owned()),
        };
        assert!(!format!("{request:?}").contains("hunter2"));
    }
}
