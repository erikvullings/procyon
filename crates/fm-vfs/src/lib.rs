//! The virtual filesystem provider abstraction (task 0016).
//!
//! Keeping the engine behind a provider trait is what allows archives, search
//! results and remote filesystems to be added later without redesigning the
//! core. Providers advertise what they can do through capability flags rather
//! than failing at call time.

mod attributes;
mod capabilities;
mod change_tracking;
mod content;
mod copy_control;
mod error;
mod identity;
mod location_validation;
mod native_hash;
mod preview;
mod provider;
mod registry;
mod text_encoding;
mod transfer;
mod types;
mod upload;
mod versions;

pub use attributes::{AttributeChange, AttributeSnapshot, AttributeSupport, EDITABLE_MODE_MASK};
pub use capabilities::ProviderCapabilities;
pub use change_tracking::{CONSERVATIVE_POLL_INTERVAL, ChangeTracking};
pub use content::{
    ContentMatch, ContentQuery, ContentQueryError, ContentSearchOutcome, looks_like_binary,
    search_content, search_content_in,
};
pub use copy_control::{CopyControl, CopyDigest};
pub use error::VfsError;
pub use identity::FileIdentity;
pub use location_validation::validate_connection_location;
pub use native_hash::{HashAlgorithm, NativeHash, decode_hex};
pub use preview::{DEFAULT_PREVIEW_MAX_BYTES, MAX_PREVIEW_EDGE, PreviewRequest, ProviderPreview};
pub use provider::FileSystemProvider;
pub use registry::ProviderRegistry;
pub use text_encoding::{DetectedEncoding, detect_text_encoding, is_utf16};
pub use transfer::{StreamTuning, TransferCapabilities, TransferEndpoint};
pub use types::{
    CarryOptions, ChangeBatch, ChangedItem, CopyCommitOptions, DirectoryPage, EntryRef,
    EntryRevision, ItemDescriptionSupport, ListOptions, MetadataLoss, PhotoFacet, ProviderChange,
    ProviderChangeStream, ProviderReadStream, ProviderWriteStream, RemoveFailure,
    RemoveFailureKind, RemoveOptions, RemoveReport, WriteOptions,
};
pub use upload::{UploadCompletion, upload_pipe};
pub use versions::{FileVersion, ShareLinkKind, ShareLinkRequest, ShareLinkScope};
