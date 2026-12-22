//! [`DriveConnectionResolver`]: the seam `fm-application` implements to turn a saved connection
//! into a valid Google Drive bearer token (the OAuth flow itself lives in `fm-auth-oauth`).

use async_trait::async_trait;
use fm_vfs::VfsError;
use zeroize::Zeroizing;

use crate::ExportPreference;

/// A Google API bearer token. `Debug` never prints it, and the buffer is wiped on drop.
#[derive(Clone)]
pub struct DriveAccessToken(Zeroizing<String>);

impl DriveAccessToken {
    /// Wraps a token value for one call.
    #[must_use]
    pub fn new(token: impl Into<String>) -> Self {
        Self(Zeroizing::new(token.into()))
    }

    /// The token text, only to build one `Authorization` header.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for DriveAccessToken {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("DriveAccessToken")
            .field(&"<redacted>")
            .finish()
    }
}

/// Resolves a connection id (the text of a saved connection's id, as it appears in a
/// `gdrive://<connection-id>/...` location) to what the provider needs.
#[async_trait]
pub trait DriveConnectionResolver: Send + Sync {
    /// A currently valid access token. [`VfsError::NotFound`] when no such connection exists,
    /// [`VfsError::CredentialRequired`] when it has no usable credential (never signed in,
    /// consent revoked or a failed refresh).
    async fn resolve(&self, connection_id: &str) -> Result<DriveAccessToken, VfsError>;

    /// What Google Docs, Sheets and Slides are exported as for this connection.
    async fn export_preference(&self, connection_id: &str) -> Result<ExportPreference, VfsError> {
        let _ = connection_id;
        Ok(ExportPreference::Office)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_contains_the_token() {
        let token = DriveAccessToken::new("ya29.secret-value");
        assert!(!format!("{token:?}").contains("secret-value"));
        assert_eq!(token.as_str(), "ya29.secret-value");
    }
}
