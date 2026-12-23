//! Streams one decoded entry of a remote archive from a blocking decoder to an async reader
//! (task 0499), so a large entry is never held in memory.

use fm_vfs::{ProviderReadStream, VfsError};
use std::{
    io::{self, Write},
    pin::Pin,
    sync::{Arc, Mutex, PoisonError},
    task::{Context, Poll},
};
use tokio::{
    io::{AsyncRead, ReadBuf},
    sync::mpsc,
};

/// Pieces in flight between the decoder and the reader.
const QUEUED_CHUNKS: usize = 16;

enum Chunk {
    Data(Vec<u8>),
    /// The entry (or the asked-for part of it) is complete. A channel that closes without this
    /// means the decoder died, which must not look like a short file.
    End,
    Failed(VfsError),
}

struct Window {
    chunks: mpsc::Sender<Chunk>,
    skip: u64,
    remaining: Option<u64>,
}

/// The decoder's end: keeps the bytes from `offset`, at most `length` of them. Cloning shares
/// the window, which RAR extraction needs.
#[derive(Clone)]
pub(crate) struct EntrySink(Arc<Mutex<Window>>);

impl EntrySink {
    /// Whether everything asked for has been written, so the decoder's "broken pipe" is success.
    fn satisfied(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remaining
            == Some(0)
    }
}

impl Write for EntrySink {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut window = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if window.remaining == Some(0) {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        let skipped =
            usize::try_from(window.skip).map_or(bytes.len(), |skip| skip.min(bytes.len()));
        window.skip -= skipped as u64;
        let mut wanted = &bytes[skipped..];
        if let Some(remaining) = window.remaining {
            let kept = usize::try_from(remaining)
                .map_or(wanted.len(), |remaining| remaining.min(wanted.len()));
            wanted = &wanted[..kept];
            window.remaining = Some(remaining - kept as u64);
        }
        if !wanted.is_empty() {
            window
                .chunks
                .blocking_send(Chunk::Data(wanted.to_vec()))
                .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct EntryStream {
    chunks: mpsc::Receiver<Chunk>,
    pending: Vec<u8>,
    taken: usize,
    done: bool,
}

impl AsyncRead for EntryStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        out: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        loop {
            if self.taken < self.pending.len() {
                let count = out.remaining().min(self.pending.len() - self.taken);
                out.put_slice(&self.pending[self.taken..self.taken + count]);
                self.taken += count;
                return Poll::Ready(Ok(()));
            }
            if self.done {
                return Poll::Ready(Ok(()));
            }
            match self.chunks.poll_recv(context) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Some(Chunk::Data(bytes))) => {
                    self.pending = bytes;
                    self.taken = 0;
                }
                Poll::Ready(Some(Chunk::End)) => self.done = true,
                Poll::Ready(Some(Chunk::Failed(error))) => {
                    return Poll::Ready(Err(io::Error::other(error.to_string())));
                }
                Poll::Ready(None) => {
                    return Poll::Ready(Err(io::ErrorKind::UnexpectedEof.into()));
                }
            }
        }
    }
}

/// Runs `decode` on a blocking thread and returns what it writes, from `offset` and at most
/// `length` bytes. A failure before the first byte fails this call; a later one fails the read.
pub(crate) async fn stream_entry(
    offset: u64,
    length: Option<u64>,
    decode: impl FnOnce(EntrySink) -> Result<(), VfsError> + Send + 'static,
) -> Result<ProviderReadStream, VfsError> {
    let (sender, mut receiver) = mpsc::channel(QUEUED_CHUNKS);
    let sink = EntrySink(Arc::new(Mutex::new(Window {
        chunks: sender.clone(),
        skip: offset,
        remaining: length,
    })));
    tokio::task::spawn_blocking(move || {
        let watched = sink.clone();
        let outcome = decode(sink);
        let last = match outcome {
            Err(error) if !watched.satisfied() => Chunk::Failed(error),
            _ => Chunk::End,
        };
        // Nobody is left to tell when the reader is gone.
        let _ = sender.blocking_send(last);
    });
    let (pending, done) = match receiver.recv().await {
        Some(Chunk::Data(bytes)) => (bytes, false),
        Some(Chunk::End) => (Vec::new(), true),
        Some(Chunk::Failed(error)) => return Err(error),
        None => {
            return Err(VfsError::Io {
                message: "reading the archive entry stopped unexpectedly".into(),
            });
        }
    };
    Ok(Box::pin(EntryStream {
        chunks: receiver,
        pending,
        taken: 0,
        done,
    }))
}
