//! Who a device is: a self-signed certificate it keeps, recognised by its SHA-256.

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use uuid::Uuid;

use crate::error::LanError;

/// SHA-256 of a device's certificate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Fingerprint(pub [u8; 32]);

impl Fingerprint {
    pub(crate) fn of(certificate: &[u8]) -> Self {
        Self(Sha256::digest(certificate).into())
    }

    /// The fingerprint in hexadecimal.
    #[must_use]
    pub fn hex(&self) -> String {
        self.0.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

/// This device's certificate and private key. The host keeps it, readable only by the person.
#[derive(Clone, Serialize, Deserialize)]
pub struct DeviceIdentity {
    /// Stays the same when the device is renamed.
    pub id: Uuid,
    certificate: Vec<u8>,
    key: Vec<u8>,
}

impl std::fmt::Debug for DeviceIdentity {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The private key stays out of logs.
        formatter
            .debug_struct("DeviceIdentity")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl DeviceIdentity {
    /// A new identity with a fresh key.
    ///
    /// # Errors
    /// A key pair cannot be generated.
    pub fn generate() -> Result<Self, LanError> {
        let generated = rcgen::generate_simple_self_signed(vec!["procyon.local".to_owned()])
            .map_err(|error| LanError::Protocol(error.to_string()))?;
        Ok(Self {
            id: Uuid::new_v4(),
            certificate: generated.cert.der().to_vec(),
            key: generated.signing_key.serialize_der(),
        })
    }

    /// What other devices pin.
    #[must_use]
    pub fn fingerprint(&self) -> Fingerprint {
        Fingerprint::of(&self.certificate)
    }

    pub(crate) fn certificate(&self) -> &[u8] {
        &self.certificate
    }

    pub(crate) fn key(&self) -> &[u8] {
        &self.key
    }
}
