//! Messages: a length, then JSON. File contents follow their message as raw bytes.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::LanError;
use crate::manifest::Manifest;

/// The version of the protocol in `docs/lan-transfer-protocol.md`.
pub const PROTOCOL_VERSION: u32 = 1;
/// The largest message taken from a device that is not known yet.
pub(crate) const SMALL_MESSAGE: usize = 16 * 1024;
/// The largest message taken at all; a file list of the most entries fits.
pub(crate) const LARGE_MESSAGE: usize = 32 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum Message {
    /// Opens every connection.
    Hello {
        version: u32,
        device_id: Uuid,
        name: String,
    },
    /// The initiator's half of the key exchange.
    Pair {
        exchange: Vec<u8>,
    },
    /// The other half, with proof that the key came out the same.
    PairReply {
        device_id: Uuid,
        name: String,
        exchange: Vec<u8>,
        proof: Vec<u8>,
    },
    PairProof {
        proof: Vec<u8>,
    },
    Paired,
    Offer {
        transfer: Uuid,
        manifest: Manifest,
    },
    Accepted,
    /// The next file, by its place in the list.
    File {
        index: usize,
    },
    /// Where to continue from; `skip` when the receiver does not want it.
    Resume {
        offset: u64,
        skip: bool,
    },
    /// After the bytes: the SHA-256 of the whole file.
    Checksum {
        sha256: [u8; 32],
    },
    /// Whether the file arrived intact.
    Stored {
        intact: bool,
    },
    Finished,
    Completed,
    Refused {
        reason: Refusal,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Refusal {
    Version,
    Pairing,
    NotPaired,
    Declined,
    Manifest,
}

impl From<Refusal> for LanError {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::Version => Self::Version(0),
            Refusal::Pairing => Self::PairingRefused,
            Refusal::NotPaired => Self::NotPaired,
            Refusal::Declined => Self::Declined,
            Refusal::Manifest => Self::Manifest("the other device refused the list".into()),
        }
    }
}

/// The one stream of a connection.
pub(crate) struct Channel {
    pub(crate) send: quinn::SendStream,
    pub(crate) receive: quinn::RecvStream,
}

impl Channel {
    pub(crate) async fn write(&mut self, message: &Message) -> Result<(), LanError> {
        let bytes =
            serde_json::to_vec(message).map_err(|error| LanError::Protocol(error.to_string()))?;
        let length = u32::try_from(bytes.len())
            .ok()
            .filter(|_| bytes.len() <= LARGE_MESSAGE)
            .ok_or_else(|| LanError::Manifest("the list is too long".into()))?;
        self.send.write_all(&length.to_be_bytes()).await?;
        self.send.write_all(&bytes).await?;
        Ok(())
    }

    pub(crate) async fn read(&mut self, limit: usize) -> Result<Message, LanError> {
        let mut length = [0; 4];
        self.receive.read_exact(&mut length).await?;
        let length = usize::try_from(u32::from_be_bytes(length)).unwrap_or(usize::MAX);
        if length > limit {
            return Err(LanError::Protocol("a message was too long".into()));
        }
        let mut bytes = vec![0; length];
        self.receive.read_exact(&mut bytes).await?;
        serde_json::from_slice(&bytes).map_err(|error| LanError::Protocol(error.to_string()))
    }

    /// Reads a message and turns a refusal into its error.
    pub(crate) async fn expect(&mut self, limit: usize) -> Result<Message, LanError> {
        match self.read(limit).await? {
            Message::Refused { reason } => Err(reason.into()),
            message => Ok(message),
        }
    }

    /// Says no, and waits briefly so the message is not cut off by the closing connection.
    pub(crate) async fn refuse(&mut self, reason: Refusal) {
        if self.write(&Message::Refused { reason }).await.is_ok() {
            self.close().await;
        }
    }

    pub(crate) async fn close(&mut self) {
        if self.send.finish().is_ok() {
            let _ =
                tokio::time::timeout(std::time::Duration::from_secs(5), self.send.stopped()).await;
        }
    }
}

pub(crate) fn unexpected(message: &Message) -> LanError {
    LanError::Protocol(format!("unexpected message {message:?}"))
}
