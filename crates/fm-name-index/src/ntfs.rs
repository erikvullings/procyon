//! The Windows name service (task 0565): the names of whole NTFS volumes, listed from the master
//! file table and followed through the change journal. Both need administrator rights, so an
//! optional service does it and answers the installing user over a named pipe.
//!
//! [`mft`], [`usn`], [`tree`] and [`protocol`] are plain code, tested on every platform; the
//! Windows calls are all in `windows`.

pub(crate) mod mft;
pub(crate) mod protocol;
pub(crate) mod tree;
pub(crate) mod usn;

#[cfg(windows)]
mod client;
#[cfg(windows)]
mod server;
#[cfg(windows)]
#[allow(unsafe_code)]
mod windows;

#[cfg(windows)]
pub use client::ServiceAccelerator;

/// What the service executable calls.
#[cfg(windows)]
pub mod ntfs_service {
    pub use super::server::{is_sid, serve};
    pub use super::windows::{PIPE_NAME, current_user_sid, program_files};
}

#[cfg(test)]
mod tests;
