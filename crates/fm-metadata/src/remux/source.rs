//! Bounded random access to an untrusted media file.

use std::io::{self, Read, Seek, SeekFrom};
use std::time::{Duration, Instant};

use super::RemuxError;

const BUFFER_BYTES: usize = 64 * 1024;

/// What one parsing call may cost.
#[derive(Debug, Clone, Copy)]
pub struct ReadLimits {
    /// Most bytes fetched from the source.
    pub max_bytes: u64,
    /// Most reads issued to the source.
    pub max_reads: u64,
    /// Wall-clock limit.
    pub timeout: Duration,
}

impl Default for ReadLimits {
    fn default() -> Self {
        Self {
            max_bytes: 512 * 1024 * 1024,
            max_reads: 2_000_000,
            timeout: Duration::from_secs(30),
        }
    }
}

/// A buffered `Read + Seek` that stops once a budget or the deadline is spent.
pub(super) struct Source<R> {
    inner: R,
    length: u64,
    buffer: Vec<u8>,
    buffer_at: u64,
    bytes_left: u64,
    reads_left: u64,
    deadline: Instant,
}

impl<R: Read + Seek> Source<R> {
    pub(super) fn new(inner: R, length: u64, limits: ReadLimits) -> Self {
        Self {
            inner,
            length,
            buffer: Vec::new(),
            buffer_at: 0,
            bytes_left: limits.max_bytes,
            reads_left: limits.max_reads,
            deadline: Instant::now() + limits.timeout,
        }
    }

    pub(super) fn len(&self) -> u64 {
        self.length
    }

    /// Starts a fresh budget for the next request.
    pub(super) fn renew(&mut self, limits: ReadLimits) {
        self.bytes_left = limits.max_bytes;
        self.reads_left = limits.max_reads;
        self.deadline = Instant::now() + limits.timeout;
    }

    fn charge(&mut self, bytes: u64) -> Result<(), RemuxError> {
        if self.reads_left == 0 || bytes > self.bytes_left || Instant::now() > self.deadline {
            return Err(RemuxError::Budget);
        }
        self.reads_left -= 1;
        self.bytes_left -= bytes;
        Ok(())
    }

    fn fill(&mut self, at: u64, out: &mut [u8]) -> Result<(), RemuxError> {
        self.charge(out.len() as u64)?;
        self.inner.seek(SeekFrom::Start(at))?;
        self.inner.read_exact(out)?;
        Ok(())
    }

    /// Reads exactly `out.len()` bytes at `at`; an error when the file is shorter.
    pub(super) fn read_at(&mut self, at: u64, out: &mut [u8]) -> Result<(), RemuxError> {
        let end = at
            .checked_add(out.len() as u64)
            .filter(|end| *end <= self.length)
            .ok_or(RemuxError::Malformed("read past the end of the file"))?;
        if at >= self.buffer_at && end <= self.buffer_at + self.buffer.len() as u64 {
            let from = (at - self.buffer_at) as usize;
            out.copy_from_slice(&self.buffer[from..from + out.len()]);
            return Ok(());
        }
        if out.len() >= BUFFER_BYTES / 2 {
            return self.fill(at, out);
        }
        let size = (self.length - at).min(BUFFER_BYTES as u64) as usize;
        let mut buffer = std::mem::take(&mut self.buffer);
        buffer.resize(size, 0);
        self.fill(at, &mut buffer)?;
        out.copy_from_slice(&buffer[..out.len()]);
        self.buffer = buffer;
        self.buffer_at = at;
        Ok(())
    }

    /// `length` bytes at `at`, refusing more than `max` before allocating.
    pub(super) fn bytes(&mut self, at: u64, length: u64, max: u64) -> Result<Vec<u8>, RemuxError> {
        if length > max || length > self.length {
            return Err(RemuxError::TooLarge);
        }
        let mut out = vec![0; usize::try_from(length).map_err(|_| RemuxError::TooLarge)?];
        self.read_at(at, &mut out)?;
        Ok(out)
    }
}

impl From<io::Error> for RemuxError {
    fn from(error: io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

/// A big-endian unsigned number of up to eight bytes.
pub(super) fn be(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .take(8)
        .fold(0, |value, byte| (value << 8) | u64::from(*byte))
}
