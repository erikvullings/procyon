//! Google Drive (API v3) virtual filesystem provider (task 0509).
//!
//! A `gdrive://<connection-id>/<path>` location addresses an item by the names shown in each
//! folder. The root lists `My Drive`, `Shared with me` and every shared drive of the account.
//! Drive allows many files of one name in a folder; [`disambiguate`] gives the later ones a stable
//! ` (2)`, ` (3)` suffix, so a path always reaches one file. Google Docs, Sheets and Slides have
//! no bytes of their own and are exported on read (see [`ExportPreference`]).
//!
//! As with the other cloud providers, OAuth and the saved connection stay outside:
//! [`DriveConnectionResolver`] is the seam `fm-application` implements to hand over a valid
//! bearer token. A resumable-upload session URL is only sent the token when it points at the
//! configured API host.

mod api;
pub mod fixture;
mod naming;
mod provider;
mod resolver;
mod upload;

pub use api::{DriveConfig, PRODUCTION_API_BASE, RetryPolicy};
pub use naming::{
    DriveName, ExportFormat, ExportPreference, disambiguate, export_format, exported_name,
};
pub use provider::GoogleDriveFileSystemProvider;
pub use resolver::{DriveAccessToken, DriveConnectionResolver};
pub use upload::UPLOAD_CHUNK_BYTES;
