//! The versions a storage service keeps of a file (task 0507): OneDrive's version history, and
//! later other services with one. The provider lists them, reads one and restores one; the
//! application layer decides how a person sees them.

use chrono::{DateTime, Utc};

/// One version of a stored file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileVersion {
    /// The service's identifier for the version; opaque to everything but the provider.
    pub id: String,
    /// When the version was saved.
    pub modified: Option<DateTime<Utc>>,
    /// Size in bytes.
    pub size: u64,
    /// Who saved it, when the service says.
    pub modified_by: Option<String>,
    /// Whether this is the version the file has now.
    pub current: bool,
}
