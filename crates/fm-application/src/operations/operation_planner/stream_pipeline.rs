//! Pipelined streaming copy (task 0493).
//!
//! The old loop read a block, wrote it, then read the next: with a remote side the two round
//! trips added up (about 4 MB/s at 30 ms and 128 KiB blocks, whatever the bandwidth). Here a
//! reader fills a bounded queue of chunks while a writer drains it, so the slower side sets the
//! speed instead of the sum of both.
//!
//! Memory: one transfer holds at most `chunk * (in_flight + 2)` bytes (queue, the chunk being
//! read and the chunk being written). Every transfer reserves that from one process-wide budget
//! first, so many concurrent copies (0443) cannot add up beyond [`BUDGET_BYTES`].
//!
//! Kept from the loop it replaces: pause waits between chunks, cancellation ends either side at
//! once, progress is reported after every write, and on any error the caller drops the writer
//! without shutting it down.

use std::sync::{Arc, OnceLock};

use fm_operations::{ExecutionError, OperationProgressReporter, PauseToken};
use fm_vfs::{StreamTuning, VfsError};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Semaphore, mpsc};
use tokio_util::sync::CancellationToken;

use super::errors::copy_stream_error;
use super::source_digests::SourceDigests;

/// Bytes all concurrent streamed copies may buffer together.
pub(super) const BUDGET_BYTES: usize = 256 * 1024 * 1024;
/// The budget is counted in KiB so it fits a semaphore's permit type.
const BUDGET_UNIT: usize = 1024;

fn budget() -> &'static Arc<Semaphore> {
    static BUDGET: OnceLock<Arc<Semaphore>> = OnceLock::new();
    BUDGET.get_or_init(|| Arc::new(Semaphore::new(BUDGET_BYTES / BUDGET_UNIT)))
}

fn cancelled() -> ExecutionError {
    VfsError::Cancelled.into()
}

/// Copies everything `reader` yields into `writer` and returns how many bytes that was; the
/// caller shuts the writer down after an `Ok`, and drops it after an `Err`. With a `digest`, every
/// byte read is hashed on the way, so a later verification never re-reads the source.
pub(super) async fn pump<R, W>(
    reader: &mut R,
    writer: &mut W,
    tuning: StreamTuning,
    pause: &PauseToken,
    cancellation: &CancellationToken,
    progress: &dyn OperationProgressReporter,
    mut digest: Option<&mut SourceDigests>,
) -> Result<u64, ExecutionError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let chunk = tuning.chunk_bytes as usize;
    let in_flight = usize::from(tuning.in_flight);
    // The queue, the chunk being filled and the chunk being written.
    let reserved = (chunk * (in_flight + 2)).min(BUDGET_BYTES) / BUDGET_UNIT;
    let _reservation = tokio::select! {
        () = cancellation.cancelled() => return Err(cancelled()),
        permit = budget().clone().acquire_many_owned(reserved.max(1) as u32) => {
            permit.map_err(|_| cancelled())?
        }
    };
    let (sender, mut receiver) = mpsc::channel::<Vec<u8>>(in_flight);

    // `move`: the sender must drop when the reader finishes, or the writer waits forever.
    let read_side = async move {
        let mut total = 0_u64;
        loop {
            pause.checkpoint().await;
            if cancellation.is_cancelled() {
                return Err(cancelled());
            }
            let mut buffer = vec![0_u8; chunk];
            let mut filled = 0;
            while filled < chunk {
                let read = tokio::select! {
                    () = cancellation.cancelled() => return Err(cancelled()),
                    result = reader.read(&mut buffer[filled..]) => {
                        result.map_err(copy_stream_error)?
                    }
                };
                if read == 0 {
                    break;
                }
                filled += read;
            }
            if filled == 0 {
                return Ok(total);
            }
            total += filled as u64;
            buffer.truncate(filled);
            if let Some(hasher) = digest.as_deref_mut() {
                hasher.update(&buffer);
            }
            let last = filled < chunk;
            tokio::select! {
                () = cancellation.cancelled() => return Err(cancelled()),
                sent = sender.send(buffer) => {
                    // The writer is gone: its error is the one that matters.
                    if sent.is_err() {
                        return Ok(total);
                    }
                }
            }
            if last {
                return Ok(total);
            }
        }
    };

    let write_side = async {
        while let Some(buffer) = receiver.recv().await {
            tokio::select! {
                () = cancellation.cancelled() => return Err(cancelled()),
                result = writer.write_all(&buffer) => {
                    result.map_err(copy_stream_error)?;
                }
            }
            progress.report_bytes(buffer.len() as u64);
        }
        Ok(())
    };

    tokio::try_join!(read_side, write_side).map(|(total, ())| total)
}

#[cfg(test)]
mod tests {
    use std::pin::Pin;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::task::{Context, Poll};
    use std::time::Duration;

    use tokio::io::ReadBuf;
    // The paused clock makes the timing tests exact: virtual time only moves when every task
    // is waiting, so machine load cannot change what they measure.
    use tokio::time::{Instant, Sleep, sleep};

    use super::*;

    /// A reader that takes `delay` to deliver each block of at most `block` bytes.
    struct SlowReader {
        remaining: usize,
        block: usize,
        delay: Duration,
        timer: Option<Pin<Box<Sleep>>>,
    }

    impl SlowReader {
        fn new(total: usize, block: usize, delay: Duration) -> Self {
            Self {
                remaining: total,
                block,
                delay,
                timer: None,
            }
        }
    }

    impl AsyncRead for SlowReader {
        fn poll_read(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<std::io::Result<()>> {
            if self.remaining == 0 {
                return Poll::Ready(Ok(()));
            }
            let delay = self.delay;
            let timer = self.timer.get_or_insert_with(|| Box::pin(sleep(delay)));
            if timer.as_mut().poll(cx).is_pending() {
                return Poll::Pending;
            }
            self.timer = None;
            let count = self.remaining.min(self.block).min(buf.remaining());
            buf.put_slice(&vec![7_u8; count]);
            self.remaining -= count;
            Poll::Ready(Ok(()))
        }
    }

    /// A writer that takes `delay` to accept each write.
    struct SlowWriter {
        written: Arc<AtomicU64>,
        delay: Duration,
        timer: Option<Pin<Box<Sleep>>>,
    }

    impl AsyncWrite for SlowWriter {
        fn poll_write(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            buf: &[u8],
        ) -> Poll<std::io::Result<usize>> {
            let delay = self.delay;
            let timer = self.timer.get_or_insert_with(|| Box::pin(sleep(delay)));
            if timer.as_mut().poll(cx).is_pending() {
                return Poll::Pending;
            }
            self.timer = None;
            self.written.fetch_add(buf.len() as u64, Ordering::Relaxed);
            Poll::Ready(Ok(buf.len()))
        }

        fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
            Poll::Ready(Ok(()))
        }

        fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
            Poll::Ready(Ok(()))
        }
    }

    fn pause() -> PauseToken {
        PauseToken::default()
    }

    async fn run(
        total: usize,
        block: usize,
        tuning: StreamTuning,
        delay: Duration,
        cancellation: &CancellationToken,
    ) -> (Result<u64, ExecutionError>, u64, Duration) {
        let written = Arc::new(AtomicU64::new(0));
        let mut reader = SlowReader::new(total, block, delay);
        let mut writer = SlowWriter {
            written: written.clone(),
            delay,
            timer: None,
        };
        let reported = AtomicU64::new(0);
        let started = Instant::now();
        let result = pump(
            &mut reader,
            &mut writer,
            tuning,
            &pause(),
            cancellation,
            &|bytes: u64| {
                reported.fetch_add(bytes, Ordering::Relaxed);
            },
            None,
        )
        .await;
        let elapsed = started.elapsed();
        assert_eq!(
            reported.load(Ordering::Relaxed),
            written.load(Ordering::Relaxed),
            "progress equals what was written"
        );
        (result, written.load(Ordering::Relaxed), elapsed)
    }

    #[tokio::test]
    async fn every_byte_arrives_and_is_reported() {
        let (result, written, _) = run(
            3 * 1024 * 1024 + 11,
            64 * 1024,
            StreamTuning::new(256 * 1024, 4),
            Duration::ZERO,
            &CancellationToken::new(),
        )
        .await;
        result.expect("copied");
        assert_eq!(written, 3 * 1024 * 1024 + 11);
    }

    #[tokio::test(start_paused = true)]
    async fn overlapping_reads_and_writes_beats_taking_turns() {
        // 8 chunks, 20 ms per read and per write: sequential is about 8 * 40 ms = 320 ms,
        // pipelined about 8 * 20 ms + one write = 180 ms.
        let total = 8 * 64 * 1024;
        let (result, written, elapsed) = run(
            total,
            64 * 1024,
            StreamTuning::new(64 * 1024, 4),
            Duration::from_millis(20),
            &CancellationToken::new(),
        )
        .await;
        result.expect("copied");
        assert_eq!(written, total as u64);
        assert!(
            elapsed < Duration::from_millis(260),
            "took {elapsed:?}, a sequential loop needs about 320 ms"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_cancel_stops_both_sides_promptly() {
        let cancellation = CancellationToken::new();
        let token = cancellation.clone();
        tokio::spawn(async move {
            sleep(Duration::from_millis(50)).await;
            token.cancel();
        });
        let (result, _, elapsed) = run(
            1024 * 1024 * 1024,
            64 * 1024,
            StreamTuning::new(64 * 1024, 4),
            Duration::from_millis(10),
            &cancellation,
        )
        .await;
        assert!(result.is_err());
        assert!(elapsed < Duration::from_millis(500), "took {elapsed:?}");
    }

    #[tokio::test]
    async fn a_failing_writer_ends_the_copy_with_its_error() {
        struct Failing;
        impl AsyncWrite for Failing {
            fn poll_write(
                self: Pin<&mut Self>,
                _: &mut Context<'_>,
                _: &[u8],
            ) -> Poll<std::io::Result<usize>> {
                Poll::Ready(Err(std::io::Error::other("disk full")))
            }
            fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
                Poll::Ready(Ok(()))
            }
            fn poll_shutdown(
                self: Pin<&mut Self>,
                _: &mut Context<'_>,
            ) -> Poll<std::io::Result<()>> {
                Poll::Ready(Ok(()))
            }
        }
        let mut reader = SlowReader::new(1024 * 1024, 64 * 1024, Duration::ZERO);
        let error = pump(
            &mut reader,
            &mut Failing,
            StreamTuning::new(64 * 1024, 2),
            &pause(),
            &CancellationToken::new(),
            &|_: u64| {},
            None,
        )
        .await
        .expect_err("fails");
        assert!(error.to_string().contains("disk full"), "{error}");
    }

    #[test]
    fn a_combined_tuning_takes_the_bigger_chunk_and_the_smaller_depth() {
        let combined = StreamTuning::SFTP.combine(StreamTuning::S3);
        assert_eq!(combined.chunk_bytes, 8 * 1024 * 1024);
        assert_eq!(combined.in_flight, 4);
        let capped = StreamTuning::new(64 * 1024 * 1024, 3).combine(StreamTuning::SFTP);
        assert_eq!(capped.chunk_bytes, StreamTuning::MAX_CHUNK_BYTES);
    }

    #[tokio::test]
    async fn the_digest_covers_every_byte_that_was_read() {
        let total = 700 * 1024 + 3;
        let mut reader = SlowReader::new(total, 64 * 1024, Duration::ZERO);
        let mut writer = SlowWriter {
            written: Arc::new(AtomicU64::new(0)),
            delay: Duration::ZERO,
            timer: None,
        };
        let mut hasher = SourceDigests::new(&[]);
        pump(
            &mut reader,
            &mut writer,
            StreamTuning::new(100 * 1024, 3),
            &pause(),
            &CancellationToken::new(),
            &|_: u64| {},
            Some(&mut hasher),
        )
        .await
        .expect("copied");
        // `SlowReader` yields 7s.
        assert_eq!(hasher.finish().blake3, blake3::hash(&vec![7_u8; total]));
    }
}
