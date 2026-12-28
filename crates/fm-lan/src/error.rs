/// Why pairing or a transfer failed.
#[derive(Debug, thiserror::Error)]
pub enum LanError {
    /// Another attempt at the same transfer is running.
    #[error("this transfer is already being received")]
    AlreadyReceiving,
    /// The network failed or the other device went away.
    #[error("connection to the other device failed: {0}")]
    Connection(String),
    /// The other device sent something this version does not accept.
    #[error("the other device broke the protocol: {0}")]
    Protocol(String),
    /// The other device speaks another protocol version.
    #[error("the other device uses protocol version {0}")]
    Version(u32),
    /// The code was wrong, used up or too old.
    #[error("the pairing code was not accepted")]
    PairingRefused,
    /// The device is not paired, or is not the one that was paired.
    #[error("this device is not paired")]
    NotPaired,
    /// The receiver said no, or did not answer in time.
    #[error("the other device declined the transfer")]
    Declined,
    /// A file name or list that is not safe to write.
    #[error("unsafe or too large file list: {0}")]
    Manifest(String),
    /// A file changed while it was being sent.
    #[error("{0} changed while it was being sent")]
    Changed(String),
    /// A file did not arrive intact.
    #[error("{0} did not arrive intact")]
    Corrupt(String),
    /// Stopped by the person.
    #[error("cancelled")]
    Cancelled,
    /// A local file could not be read or written.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

macro_rules! connection_error {
    ($($error:ty),+) => {$(
        impl From<$error> for LanError {
            fn from(error: $error) -> Self {
                Self::Connection(error.to_string())
            }
        }
    )+};
}

connection_error!(
    quinn::ConnectionError,
    quinn::ConnectError,
    quinn::WriteError,
    quinn::ReadError,
    quinn::ReadExactError,
    quinn::ClosedStream
);
