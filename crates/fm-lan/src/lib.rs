//! Sending files between two computers on the same network (task 0453): discovery, pairing with a
//! short code, and verified, resumable transfers over QUIC. The protocol is described in
//! `docs/lan-transfer-protocol.md`. This crate knows nothing about the rest of Procyon.

mod discovery;
mod error;
mod identity;
mod manifest;
mod node;
mod pairing;
mod receive;
mod send;
mod tls;
mod wire;

pub use discovery::{DiscoveredDevice, Discovery};
pub use error::LanError;
pub use identity::{DeviceIdentity, Fingerprint};
pub use manifest::{Entry, EntryKind, Manifest, safe_name};
pub use node::{IncomingOffer, Node, Peers};
pub use pairing::PairingCode;
pub use receive::{ConflictPolicy, Received};
pub use send::{Sent, Source};
pub use wire::PROTOCOL_VERSION;

/// Told how far a transfer is.
pub trait Progress: Send + Sync {
    /// `bytes` more of the file `name` are through.
    fn advanced(&self, name: &str, bytes: u64);
}
