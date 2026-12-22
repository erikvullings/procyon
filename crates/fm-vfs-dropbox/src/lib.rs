//! Dropbox (API v2) virtual filesystem provider (task 0509).
//!
//! A `dropbox://<connection-id>/<path>` location addresses an item by its path in the account,
//! which is how the Dropbox API addresses it too. OAuth and the saved connection stay outside:
//! [`DropboxConnectionResolver`] is the seam `fm-application` implements to hand over a valid
//! bearer token.
//!
//! Uploads go up as one request when the file fits one piece and as an upload session otherwise;
//! the `content_hash` Dropbox reports is compared with [`ContentHasher`] over the bytes written.

mod api;
mod content_hash;
pub mod fixture;
mod provider;
mod resolver;
mod upload;

pub use api::{DropboxConfig, PRODUCTION_API_BASE, PRODUCTION_CONTENT_BASE, RetryPolicy};
pub use content_hash::{BLOCK_SIZE, ContentHasher, content_hash};
pub use provider::DropboxFileSystemProvider;
pub use resolver::{DropboxAccessToken, DropboxConnectionResolver};
pub use upload::UPLOAD_CHUNK_BYTES;
