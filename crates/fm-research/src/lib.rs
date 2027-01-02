//! Research records (task 0574): content collected from videos, channels and sites as JSON Lines, in
//! a [`Collection`] folder that later runs bring up to date.
//!
//! Updating only appends: bytes already in a file never change, and a record that is already there
//! is skipped. What is known comes from the files themselves, so a lost state file does no harm.
//! Everything here is blocking file access; async hosts call it on a blocking thread.

mod address;
mod collection;
mod error;
mod files;
mod known;
mod layout;
mod lines;
mod record;

pub use address::{canonical_url, youtube_video_id};
pub use collection::{
    AppendReport, ChannelDetails, Collection, CollectionSettings, CollectionWriter, SourceKind,
    SourceRef, SourceState,
};
pub use error::ResearchError;
pub use layout::{ConvertReport, Layout};
pub use record::{Channel, RESEARCH_FORMAT, RecordType, ResearchRecord, Segment};
