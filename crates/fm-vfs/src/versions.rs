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

/// What a share link lets the people who hold it do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareLinkKind {
    /// Read the item.
    View,
    /// Read and change the item.
    Edit,
}

/// Who may use a share link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareLinkScope {
    /// Anyone in the account's organisation.
    Organization,
    /// Anyone who has the link, signed in or not; a tenant may forbid it.
    Anonymous,
}

/// A request for a link that others can open the item through (task 0507).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareLinkRequest {
    /// What the link allows.
    pub kind: ShareLinkKind,
    /// Who may use it.
    pub scope: ShareLinkScope,
    /// When the link stops working; `None` keeps it until revoked.
    pub expires: Option<DateTime<Utc>>,
}
