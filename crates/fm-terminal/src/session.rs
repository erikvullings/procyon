//! One shell: its process or SSH channel, the views it is shown in and the output kept for views
//! that attach later.

use std::collections::{HashSet, VecDeque};
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use fm_application::RemoteShellWriter;
use portable_pty::{Child, MasterPty};
use uuid::Uuid;

use crate::registry::{TerminalError, TerminalEvent, TerminalSink, TerminalSize, backend};

/// The most output kept per session to replay into a view that attaches later.
const HISTORY_LIMIT: usize = 4 * 1024 * 1024;
/// How far past the limit a line feed is looked for when trimming the history.
const HISTORY_CUT_SCAN: usize = 64 * 1024;
/// Input waiting for a local shell beyond this is refused; a single paste is always accepted.
const MAX_QUEUED_INPUT: usize = 4 * 1024 * 1024;

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A local PTY. Writes happen on a thread of their own, because a shell that does not read its
/// input blocks them.
pub(crate) struct LocalBackend {
    child: Box<dyn Child + Send + Sync>,
    master: Box<dyn MasterPty + Send>,
    input: mpsc::Sender<Vec<u8>>,
    queued: Arc<AtomicUsize>,
    closed: Arc<AtomicBool>,
}

impl LocalBackend {
    pub(crate) fn new(
        child: Box<dyn Child + Send + Sync>,
        master: Box<dyn MasterPty + Send>,
        mut writer: Box<dyn Write + Send>,
    ) -> Self {
        let (input, waiting) = mpsc::channel::<Vec<u8>>();
        let queued = Arc::new(AtomicUsize::new(0));
        let closed = Arc::new(AtomicBool::new(false));
        let thread_queued = Arc::clone(&queued);
        let thread_closed = Arc::clone(&closed);
        std::thread::spawn(move || {
            // Dropping the writer types a line feed and end-of-file into the PTY, so it is only
            // dropped once the backend is, after the shell has been killed.
            for data in waiting {
                if !thread_closed.load(Ordering::Acquire) {
                    let _ = writer.write_all(&data).and_then(|()| writer.flush());
                }
                thread_queued.fetch_sub(data.len(), Ordering::AcqRel);
            }
        });
        Self {
            child,
            master,
            input,
            queued,
            closed,
        }
    }

    fn write(&self, data: &[u8]) -> Result<(), TerminalError> {
        let waiting = self.queued.load(Ordering::Acquire);
        if waiting > 0 && waiting + data.len() > MAX_QUEUED_INPUT {
            return Err(TerminalError::InputOverflow);
        }
        self.queued.fetch_add(data.len(), Ordering::AcqRel);
        self.input.send(data.to_vec()).map_err(backend)
    }
}

impl Drop for LocalBackend {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
        // Fails only for a child that is already gone. The fields, and with them the writer, are
        // dropped after this, so a half-typed command never reaches a living shell.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A shell channel over SSH, closed when dropped.
pub(crate) struct RemoteBackend {
    pub(crate) writer: RemoteShellWriter,
    pub(crate) runtime: tokio::runtime::Handle,
    /// Dropped with the backend, which stops the reader: closing a channel does not end it.
    pub(crate) _stop: tokio::sync::oneshot::Sender<()>,
}

impl Drop for RemoteBackend {
    fn drop(&mut self) {
        let writer = self.writer.clone();
        self.runtime.spawn(async move {
            // Fails only when the connection is already gone.
            let _ = writer.close().await;
        });
    }
}

pub(crate) enum Backend {
    Local(LocalBackend),
    Remote(RemoteBackend),
}

/// Everything that has to change together, so that a replay and the live output neither overlap
/// nor leave a gap.
struct Output {
    history: VecDeque<u8>,
    views: Vec<(u64, TerminalSink)>,
    next_view: u64,
    owners: HashSet<Uuid>,
    /// When there was last input, output or a view leaving.
    active_at: Instant,
    ended: bool,
}

pub(crate) struct Session {
    key: String,
    backend: Mutex<Option<Backend>>,
    output: Mutex<Output>,
}

impl Session {
    pub(crate) fn new(key: String, backend: Backend) -> Self {
        Self {
            key,
            backend: Mutex::new(Some(backend)),
            output: Mutex::new(Output {
                history: VecDeque::new(),
                views: Vec::new(),
                next_view: 0,
                owners: HashSet::new(),
                active_at: Instant::now(),
                ended: false,
            }),
        }
    }

    pub(crate) fn key(&self) -> &str {
        &self.key
    }

    /// Replays the history into `sink` and subscribes it. Gives the sink back when the session
    /// has already ended.
    pub(crate) fn attach(
        &self,
        sink: TerminalSink,
        owner: Option<Uuid>,
    ) -> Result<u64, TerminalSink> {
        let mut output = lock(&self.output);
        if output.ended {
            return Err(sink);
        }
        output.next_view += 1;
        let view = output.next_view;
        output.owners.extend(owner);
        if !output.history.is_empty() {
            let (front, back) = output.history.as_slices();
            let _ = sink(TerminalEvent::Output([front, back].concat()));
        }
        output.views.push((view, sink));
        Ok(view)
    }

    pub(crate) fn detach(&self, view: u64) {
        let mut output = lock(&self.output);
        output.views.retain(|(id, _)| *id != view);
        output.active_at = Instant::now();
    }

    pub(crate) fn record_and_broadcast(&self, bytes: &[u8]) {
        let mut output = lock(&self.output);
        if output.ended {
            return;
        }
        append_history(&mut output.history, bytes);
        output.active_at = Instant::now();
        output
            .views
            .retain(|(_, sink)| sink(TerminalEvent::Output(bytes.to_vec())));
    }

    /// Tells every view the shell exited and ends its process or channel.
    pub(crate) fn end(&self) {
        {
            let mut output = lock(&self.output);
            output.ended = true;
            for (_, sink) in output.views.drain(..) {
                let _ = sink(TerminalEvent::Exited);
            }
        }
        if let Some(backend) = lock(&self.backend).take() {
            // Killing and reaping a child takes a moment.
            std::thread::spawn(move || drop(backend));
        }
    }

    pub(crate) fn is_owned_by(&self, owner: Uuid) -> bool {
        lock(&self.output).owners.contains(&owner)
    }

    pub(crate) fn is_idle(&self, timeout: Duration) -> bool {
        let output = lock(&self.output);
        output.views.is_empty() && output.active_at.elapsed() >= timeout
    }

    /// Never blocks on a local shell that is not reading.
    pub(crate) async fn write(&self, id: &str, data: &[u8]) -> Result<(), TerminalError> {
        lock(&self.output).active_at = Instant::now();
        let writer = match lock(&self.backend).as_ref() {
            Some(Backend::Local(local)) => return local.write(data),
            Some(Backend::Remote(remote)) => remote.writer.clone(),
            None => return Err(TerminalError::UnknownSession(id.into())),
        };
        writer.write(data).await.map_err(backend)
    }

    pub(crate) async fn resize(&self, id: &str, size: TerminalSize) -> Result<(), TerminalError> {
        let writer = match lock(&self.backend).as_ref() {
            Some(Backend::Local(local)) => {
                return local.master.resize(size.pty()).map_err(backend);
            }
            Some(Backend::Remote(remote)) => remote.writer.clone(),
            None => return Err(TerminalError::UnknownSession(id.into())),
        };
        writer
            .resize(u32::from(size.columns), u32::from(size.rows))
            .await
            .map_err(backend)
    }
}

/// Keeps the newest [`HISTORY_LIMIT`] bytes, cutting after a nearby line feed so the replay does
/// not start inside an escape sequence or a UTF-8 character. Costs what it removes, not what it
/// keeps.
fn append_history(history: &mut VecDeque<u8>, bytes: &[u8]) {
    history.extend(bytes);
    let excess = history.len().saturating_sub(HISTORY_LIMIT);
    if excess == 0 {
        return;
    }
    let scan_end = history.len().min(excess + HISTORY_CUT_SCAN);
    let cut = history
        .range(excess..scan_end)
        .position(|&byte| byte == b'\n')
        .map_or(excess, |offset| excess + offset + 1);
    history.drain(..cut);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_is_bounded_and_cut_at_a_line_start() {
        let mut history = VecDeque::new();
        let line = b"0123456789abcde\n";
        for _ in 0..(HISTORY_LIMIT / line.len() + 100) {
            append_history(&mut history, line);
        }
        assert!(history.len() <= HISTORY_LIMIT);
        assert!(history.iter().take(4).eq(b"0123"));
        assert_eq!(history.back(), Some(&b'\n'));
    }

    #[test]
    fn output_without_a_nearby_line_feed_is_cut_at_the_limit_not_thrown_away() {
        let mut history = VecDeque::new();
        append_history(&mut history, &vec![b'x'; HISTORY_LIMIT]);
        append_history(&mut history, b"progress\n");
        assert_eq!(history.len(), HISTORY_LIMIT);
    }
}
