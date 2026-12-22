//! [`DropboxConnectionResolver`]: the seam `fm-application` implements to turn a saved
//! connection into a valid Dropbox bearer token (the OAuth flow itself lives in `fm-auth-oauth`).

use async_trait::async_trait;
use fm_vfs::VfsError;
use zeroize::Zeroizing;

/// A Dropbox bearer token. `Debug` never prints it, and the buffer is wiped on drop.
#[derive(Clone)]
pub struct DropboxAccessToken(Zeroizing<String>);

impl DropboxAccessToken {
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

impl std::fmt::Debug for DropboxAccessToken {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("DropboxAccessToken")
            .field(&"<redacted>")
            .finish()
    }
}

/// Resolves a connection id (as it appears in a `dropbox://<connection-id>/...` location) to a
/// currently valid access token.
#[async_trait]
pub trait DropboxConnectionResolver: Send + Sync {
    /// [`VfsError::NotFound`] when no such connection exists, [`VfsError::CredentialRequired`]
    /// when it has no usable credential (never signed in, consent revoked or a failed refresh).
    async fn resolve(&self, connection_id: &str) -> Result<DropboxAccessToken, VfsError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_contains_the_token() {
        let token = DropboxAccessToken::new("sl.secret-value");
        assert!(!format!("{token:?}").contains("secret-value"));
        assert_eq!(token.as_str(), "sl.secret-value");
    }
}
