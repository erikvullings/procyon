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
//! A paused transfer writes what it has queued, then gives its whole reservation back and takes
//! one again on resume, so it never starves the copies that are running.
//!
//! Kept from the loop it replaces: pause waits between chunks, cancellation ends either side at
//! once, progress is reported after every write, and on any error the caller drops the writer
//! without shutting it down.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use fm_operations::{ExecutionError, OperationProgressReporter, PauseToken};
use fm_vfs::{StreamTuning, VfsError};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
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

/// Chunks the queue may hold when a transfer starts; it grows towards the provider's own
/// `in_flight` while that helps.
const INITIAL_QUEUE: usize = 2;
/// Times the writer must find the queue empty, after the reader was held back by a full one,
/// before the queue grows by one chunk.
const STARVATIONS_BEFORE_GROWTH: u32 = 2;

/// How big a transfer's buffers are and where their memory comes from.
#[derive(Clone, Copy)]
struct Buffers<'a> {
    tuning: StreamTuning,
    /// Counted in [`BUDGET_UNIT`]s, shared by everyone it is handed to.
    budget: &'a Arc<Semaphore>,
}

/// What a transfer measured about itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PumpStats {
    /// Bytes copied.
    bytes: u64,
    /// The most chunks the queue was allowed to hold.
    peak_queue: usize,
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
    digest: Option<&mut SourceDigests>,
) -> Result<u64, ExecutionError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    pump_measured(
        reader,
        writer,
        Buffers {
            tuning,
            budget: budget(),
        },
        pause,
        cancellation,
        progress,
        digest,
    )
    .await
    .map(|stats| stats.bytes)
}

/// [`pump`], drawing its buffers from a given budget and also reporting how deep the queue got.
///
/// The queue starts at [`INITIAL_QUEUE`] chunks and the transfer reserves memory for that only.
/// When the reader is held back by a full queue and the writer later finds it empty, the two
/// sides take turns being the slow one, and a deeper queue evens that out: it grows by one chunk
/// (up to the provider's `in_flight`) if the global budget has room. A side that is slow all the
/// time never triggers it, since a deeper queue would not make it faster.
async fn pump_measured<R, W>(
    reader: &mut R,
    writer: &mut W,
    Buffers { tuning, budget }: Buffers<'_>,
    pause: &PauseToken,
    cancellation: &CancellationToken,
    progress: &dyn OperationProgressReporter,
    mut digest: Option<&mut SourceDigests>,
) -> Result<PumpStats, ExecutionError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let chunk = tuning.chunk_bytes as usize;
    let maximum_queue = usize::from(tuning.in_flight);
    let mut queue = INITIAL_QUEUE.min(maximum_queue);
    // Chunks that exist at once: the queue, the one being filled and the one being written.
    let units = |chunks: usize| (chunk * chunks).min(BUDGET_BYTES) / BUDGET_UNIT;
    let reserve = async |chunks: usize| {
        tokio::select! {
            () = cancellation.cancelled() => Err(cancelled()),
            permit = budget.clone().acquire_many_owned(units(chunks).max(1) as u32) => {
                permit.map_err(|_| cancelled())
            }
        }
    };
    // Both sides run in this one task; the locks only keep the future `Send`.
    let reservations = Mutex::new(vec![reserve(queue + 2).await?]);
    let queue_depth = AtomicUsize::new(queue);
    let (reservations, queue_depth) = (&reservations, &queue_depth);
    // One slot per chunk that may exist; a chunk keeps its slot until it is written.
    let slots = Arc::new(Semaphore::new(queue + 2));
    let (sender, mut receiver) =
        mpsc::channel::<(Vec<u8>, OwnedSemaphorePermit)>(maximum_queue + 2);
    let held_back = AtomicBool::new(false);
    let held_back = &held_back;

    // `move`: the sender must drop when the reader finishes, or the writer waits forever.
    let read_side = {
        let slots = Arc::clone(&slots);
        async move {
            let mut total = 0_u64;
            loop {
                if cancellation.is_cancelled() {
                    return Err(cancelled());
                }
                let slot = match Arc::clone(&slots).try_acquire_owned() {
                    Ok(slot) => slot,
                    Err(_) => {
                        held_back.store(true, Ordering::Release);
                        tokio::select! {
                            () = cancellation.cancelled() => return Err(cancelled()),
                            slot = Arc::clone(&slots).acquire_owned() => {
                                slot.map_err(|_| cancelled())?
                            }
                        }
                    }
                };
                if pause.is_paused() {
                    drop(slot);
                    // Every slot free again means everything queued has been written.
                    let chunks = queue_depth.load(Ordering::Acquire) + 2;
                    let drained = tokio::select! {
                        () = cancellation.cancelled() => return Err(cancelled()),
                        all = slots.acquire_many(chunks as u32) => all.map_err(|_| cancelled())?,
                    };
                    reservations
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .clear();
                    tokio::select! {
                        () = cancellation.cancelled() => return Err(cancelled()),
                        () = pause.checkpoint() => {}
                    }
                    let again = reserve(chunks).await?;
                    reservations
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .push(again);
                    drop(drained);
                    continue;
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
                // The channel has room for every slot, so this never waits.
                if sender.send((buffer, slot)).await.is_err() {
                    // The writer is gone: its error is the one that matters.
                    return Ok(total);
                }
                if last {
                    return Ok(total);
                }
            }
        }
    };

    let write_side = async {
        let mut starved = 0_u32;
        let mut first = true;
        loop {
            let (buffer, _slot) = match receiver.try_recv() {
                Ok(next) => next,
                Err(mpsc::error::TryRecvError::Disconnected) => break,
                Err(mpsc::error::TryRecvError::Empty) => {
                    // The very first chunk always has to be waited for.
                    if !first && !pause.is_paused() && held_back.load(Ordering::Acquire) {
                        starved += 1;
                        if starved >= STARVATIONS_BEFORE_GROWTH
                            && queue < maximum_queue
                            && let Ok(extra) = budget
                                .clone()
                                .try_acquire_many_owned(units(1).max(1) as u32)
                        {
                            reservations
                                .lock()
                                .unwrap_or_else(|error| error.into_inner())
                                .push(extra);
                            slots.add_permits(1);
                            queue += 1;
                            queue_depth.store(queue, Ordering::Release);
                            starved = 0;
                        }
                    }
                    match receiver.recv().await {
                        Some(next) => next,
                        None => break,
                    }
                }
            };
            first = false;
            tokio::select! {
                () = cancellation.cancelled() => return Err(cancelled()),
                result = writer.write_all(&buffer) => {
                    result.map_err(copy_stream_error)?;
                }
            }
            progress.report_bytes(buffer.len() as u64);
        }
        Ok(queue)
    };

    let (bytes, peak_queue) = tokio::try_join!(read_side, write_side)?;
    Ok(PumpStats { bytes, peak_queue })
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

    /// A reader that takes `delay` to deliver each block of at most `block` bytes, or the delay
    /// `pattern` gives for that block when set.
    struct SlowReader {
        remaining: usize,
        block: usize,
        delay: Duration,
        pattern: Option<fn(usize) -> Duration>,
        blocks: usize,
        timer: Option<Pin<Box<Sleep>>>,
    }

    impl SlowReader {
        fn new(total: usize, block: usize, delay: Duration) -> Self {
            Self {
                remaining: total,
                block,
                delay,
                pattern: None,
                blocks: 0,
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
            let delay = self
                .pattern
                .map_or(self.delay, |pattern| pattern(self.blocks));
            let timer = self.timer.get_or_insert_with(|| Box::pin(sleep(delay)));
            if timer.as_mut().poll(cx).is_pending() {
                return Poll::Pending;
            }
            self.timer = None;
            self.blocks += 1;
            let count = self.remaining.min(self.block).min(buf.remaining());
            buf.put_slice(&vec![7_u8; count]);
            self.remaining -= count;
            Poll::Ready(Ok(()))
        }
    }

    /// A writer that takes `delay` to accept each write, or the delay `pattern` gives for that
    /// write when set.
    struct SlowWriter {
        written: Arc<AtomicU64>,
        delay: Duration,
        pattern: Option<fn(usize) -> Duration>,
        writes: usize,
        timer: Option<Pin<Box<Sleep>>>,
    }

    impl AsyncWrite for SlowWriter {
        fn poll_write(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            buf: &[u8],
        ) -> Poll<std::io::Result<usize>> {
            let delay = self
                .pattern
                .map_or(self.delay, |pattern| pattern(self.writes));
            let timer = self.timer.get_or_insert_with(|| Box::pin(sleep(delay)));
            if timer.as_mut().poll(cx).is_pending() {
                return Poll::Pending;
            }
            self.timer = None;
            self.writes += 1;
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
            pattern: None,
            writes: 0,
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
            pattern: None,
            writes: 0,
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

    /// Runs a 1000-byte-chunk transfer of 40 chunks with the given per-block delays and returns
    /// how deep the queue got (up to 8 allowed).
    async fn peak_queue(
        reader_pattern: fn(usize) -> Duration,
        writer_pattern: fn(usize) -> Duration,
    ) -> usize {
        let mut reader = SlowReader::new(40_000, 1000, Duration::ZERO);
        reader.pattern = Some(reader_pattern);
        let mut writer = SlowWriter {
            written: Arc::new(AtomicU64::new(0)),
            delay: Duration::ZERO,
            pattern: Some(writer_pattern),
            writes: 0,
            timer: None,
        };
        let stats = pump_measured(
            &mut reader,
            &mut writer,
            Buffers {
                tuning: StreamTuning::new(1000, 8),
                budget: budget(),
            },
            &pause(),
            &CancellationToken::new(),
            &|_: u64| {},
            None,
        )
        .await
        .expect("copied");
        assert_eq!(stats.bytes, 40_000);
        stats.peak_queue
    }

    #[tokio::test(start_paused = true)]
    async fn transfers_sharing_a_budget_wait_for_each_other() {
        // Room for one transfer of 64 KiB chunks and a starting queue of two: the second may
        // only start once the first has released its buffers.
        let tuning = StreamTuning::new(64 * 1024, 2);
        let budget = Arc::new(Semaphore::new(
            (64 * 1024 * (INITIAL_QUEUE + 2)) / BUDGET_UNIT,
        ));
        let copy = async || {
            let mut reader = SlowReader::new(4 * 64 * 1024, 64 * 1024, Duration::from_millis(10));
            let mut writer = SlowWriter {
                written: Arc::new(AtomicU64::new(0)),
                delay: Duration::from_millis(10),
                pattern: None,
                writes: 0,
                timer: None,
            };
            pump_measured(
                &mut reader,
                &mut writer,
                Buffers {
                    tuning,
                    budget: &budget,
                },
                &pause(),
                &CancellationToken::new(),
                &|_: u64| {},
                None,
            )
            .await
            .expect("copied");
        };
        let started = Instant::now();
        copy().await;
        let alone = started.elapsed();
        let started = Instant::now();
        tokio::join!(copy(), copy());
        assert!(started.elapsed() >= alone * 2, "the budget did not hold");
    }

    #[tokio::test(start_paused = true)]
    async fn a_paused_copy_gives_its_buffers_back_and_takes_them_again() {
        let tuning = StreamTuning::new(64 * 1024, 2);
        // Room for exactly one transfer.
        let room = (64 * 1024 * (INITIAL_QUEUE + 2)) / BUDGET_UNIT;
        let budget = Arc::new(Semaphore::new(room));
        let total = 8 * 64 * 1024;
        let copy = async |pause: PauseToken| {
            let mut reader = SlowReader::new(total, 64 * 1024, Duration::from_millis(10));
            let mut writer = SlowWriter {
                written: Arc::new(AtomicU64::new(0)),
                delay: Duration::from_millis(10),
                pattern: None,
                writes: 0,
                timer: None,
            };
            pump_measured(
                &mut reader,
                &mut writer,
                Buffers {
                    tuning,
                    budget: &budget,
                },
                &pause,
                &CancellationToken::new(),
                &|_: u64| {},
                None,
            )
            .await
            .expect("copied")
            .bytes
        };
        let paused = PauseToken::default();
        let control = paused.clone();
        let others = async {
            sleep(Duration::from_millis(25)).await;
            control.pause();
            // A second copy gets the whole budget while the first is paused.
            let second = tokio::time::timeout(Duration::from_secs(5), copy(pause())).await;
            assert_eq!(
                budget.available_permits(),
                room,
                "nothing is held while paused"
            );
            control.resume();
            second.expect("the paused copy kept the budget")
        };
        let (first, second) = tokio::join!(copy(paused), others);
        assert_eq!((first, second), (total as u64, total as u64));
        assert_eq!(budget.available_permits(), room);
    }

    #[tokio::test(start_paused = true)]
    async fn the_queue_deepens_when_the_two_sides_take_turns_being_slow() {
        // The writer is slow for four chunks, then the reader is: the queue fills, then runs dry.
        let peak = peak_queue(
            |index| Duration::from_millis(if index % 8 < 4 { 1 } else { 40 }),
            |index| Duration::from_millis(if index % 8 < 4 { 40 } else { 1 }),
        )
        .await;
        assert!(peak > INITIAL_QUEUE, "the queue stayed at {peak}");
        assert!(peak <= 8);
    }

    #[tokio::test(start_paused = true)]
    async fn a_side_that_is_always_the_slow_one_does_not_deepen_the_queue() {
        let slow_reader =
            peak_queue(|_| Duration::from_millis(20), |_| Duration::from_millis(1)).await;
        let slow_writer =
            peak_queue(|_| Duration::from_millis(1), |_| Duration::from_millis(20)).await;
        assert_eq!(slow_reader, INITIAL_QUEUE);
        assert_eq!(slow_writer, INITIAL_QUEUE);
    }
}
