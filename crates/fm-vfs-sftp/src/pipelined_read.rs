//! Reading with many `SSH_FXP_READ` requests in flight (task 0504).
//!
//! SFTP throughput is data in flight divided by the round trip. The stock `russh_sftp::File`
//! waits for each reply before sending the next request, so it moves one block per round trip
//! (about 1 MB/s at 30 ms with 32 KiB blocks). [`PipelinedReader`] keeps up to `depth` requests
//! outstanding on a [`RawSftpSession`] and yields their data in file order.
//!
//! A server may answer a read with fewer bytes than asked. Every later request then starts
//! beyond the gap, so those replies are dropped and reading restarts at the first missing byte.

use std::collections::VecDeque;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, ready};

use russh_sftp::client::RawSftpSession;
use russh_sftp::client::error::Error;
use russh_sftp::protocol::StatusCode;
use tokio::io::{AsyncRead, ReadBuf};

/// Requests kept in flight (OpenSSH's `sftp` uses 64).
pub(crate) const DEFAULT_DEPTH: usize = 64;
/// Block size when the server states no limit (OpenSSH's default).
const DEFAULT_BLOCK: u32 = 32 * 1024;
/// Largest block asked for, whatever the server allows.
const MAX_BLOCK: u32 = 256 * 1024;

/// The block size for a server that allows reads of `max_read` bytes, if it said.
pub(crate) fn block_size(max_read: Option<u64>) -> u32 {
    match max_read {
        Some(limit) => u32::try_from(limit)
            .unwrap_or(MAX_BLOCK)
            .clamp(1, MAX_BLOCK),
        None => DEFAULT_BLOCK,
    }
}

/// A session and file handle to continue reading with after the connection dropped.
pub(crate) type Reopened = Option<(Arc<RawSftpSession>, String)>;

/// Opens the file again at a byte offset on a fresh connection; `None` when that fails.
pub(crate) type Reopen =
    Arc<dyn Fn(u64) -> Pin<Box<dyn Future<Output = Reopened> + Send>> + Send + Sync>;

/// Times a read may reconnect without making progress in between.
const RECONNECTS: u8 = 2;

type Reply = Result<Option<Vec<u8>>, Error>;

struct Request {
    offset: u64,
    length: u32,
    reply: Pin<Box<dyn Future<Output = Reply> + Send>>,
    /// The answer, once it arrived; a finished future must not be polled again.
    done: Option<Reply>,
}

impl Request {
    fn poll(&mut self, cx: &mut Context<'_>) {
        if self.done.is_none()
            && let Poll::Ready(reply) = self.reply.as_mut().poll(cx)
        {
            self.done = Some(reply);
        }
    }
}

/// Reads one remote file sequentially from `start`, `depth` requests ahead.
pub(crate) struct PipelinedReader {
    session: Arc<RawSftpSession>,
    handle: String,
    block: u32,
    depth: usize,
    /// Offset the next new request asks for.
    next_offset: u64,
    /// Offset of the next byte to hand out.
    position: u64,
    in_flight: VecDeque<Request>,
    pending: Vec<u8>,
    pending_at: usize,
    ended: bool,
    reopen: Option<Reopen>,
    reconnects_left: u8,
    reconnecting: Option<Pin<Box<dyn Future<Output = Reopened> + Send>>>,
}

impl PipelinedReader {
    pub(crate) fn new(
        session: Arc<RawSftpSession>,
        handle: String,
        start: u64,
        block: u32,
        depth: usize,
    ) -> Self {
        Self {
            session,
            handle,
            block,
            depth: depth.max(1),
            next_offset: start,
            position: start,
            in_flight: VecDeque::new(),
            pending: Vec::new(),
            pending_at: 0,
            ended: false,
            reopen: None,
            reconnects_left: RECONNECTS,
            reconnecting: None,
        }
    }

    /// Lets the reader continue from the first unread byte on a new connection when this one
    /// fails (task 0504).
    pub(crate) fn with_reopen(mut self, reopen: Reopen) -> Self {
        self.reopen = Some(reopen);
        self
    }

    fn top_up(&mut self) {
        while !self.ended && self.in_flight.len() < self.depth {
            let (offset, length) = (self.next_offset, self.block);
            let session = self.session.clone();
            let handle = self.handle.clone();
            let reply = Box::pin(async move {
                match session.read(handle, offset, length).await {
                    Ok(data) => Ok(Some(data.data)),
                    Err(Error::Status(status)) if status.status_code == StatusCode::Eof => Ok(None),
                    Err(error) => Err(error),
                }
            });
            self.in_flight.push_back(Request {
                offset,
                length,
                reply,
                done: None,
            });
            self.next_offset += u64::from(length);
        }
    }
}

impl AsyncRead for PipelinedReader {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = &mut *self;
        loop {
            if let Some(reconnecting) = this.reconnecting.as_mut() {
                let reopened = ready!(reconnecting.as_mut().poll(cx));
                this.reconnecting = None;
                let Some((session, handle)) = reopened else {
                    return Poll::Ready(Err(io::Error::other(
                        "the SFTP connection dropped and could not be reopened",
                    )));
                };
                this.session = session;
                this.handle = handle;
                this.next_offset = this.position;
            }
            if this.pending_at < this.pending.len() {
                let take = (this.pending.len() - this.pending_at).min(buf.remaining());
                buf.put_slice(&this.pending[this.pending_at..this.pending_at + take]);
                this.pending_at += take;
                this.position += take as u64;
                return Poll::Ready(Ok(()));
            }
            this.top_up();
            if this.in_flight.is_empty() {
                // Nothing in flight and nothing to ask for: the end of the file.
                return Poll::Ready(Ok(()));
            }
            // Poll every request so all of them get sent, not only the one we wait for.
            for request in &mut this.in_flight {
                request.poll(cx);
            }
            if this
                .in_flight
                .front()
                .is_none_or(|front| front.done.is_none())
            {
                return Poll::Pending;
            }
            let Some(mut request) = this.in_flight.pop_front() else {
                continue;
            };
            let Some(reply) = request.done.take() else {
                continue;
            };
            match reply {
                Err(error) => {
                    // A reply the server sent (permission denied, ...) is final; a dead link is
                    // retried on a new connection from the first byte not yet handed out.
                    let dropped = !matches!(error, Error::Status(_));
                    if let (true, true, Some(reopen)) =
                        (dropped, this.reconnects_left > 0, this.reopen.clone())
                    {
                        this.reconnects_left -= 1;
                        this.in_flight.clear();
                        this.reconnecting = Some(reopen(this.position));
                        continue;
                    }
                    return Poll::Ready(Err(io::Error::other(error.to_string())));
                }
                Ok(None) => {
                    this.in_flight.clear();
                    this.ended = true;
                    return Poll::Ready(Ok(()));
                }
                Ok(Some(data)) => {
                    let got = data.len() as u64;
                    if got < u64::from(request.length) {
                        // A short reply leaves a gap before every later request.
                        this.in_flight.clear();
                        this.next_offset = request.offset + got;
                    }
                    this.reconnects_left = RECONNECTS;
                    this.pending = data;
                    this.pending_at = 0;
                }
            }
        }
    }
}

impl Drop for PipelinedReader {
    fn drop(&mut self) {
        let session = self.session.clone();
        let handle = std::mem::take(&mut self.handle);
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                let _ = session.close(handle).await;
            });
        }
    }
}
