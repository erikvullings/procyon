//! Counts open event streams, so work done only for their listeners ends when the last one goes
//! (task 0517). A browser tab that closes sends nothing else.

use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// How long a client has to reconnect before it counts as gone.
const RECONNECT_GRACE: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Streams {
    open: usize,
    opened: u64,
}

/// The server's open event streams.
pub(crate) struct EventPresence {
    streams: Mutex<Streams>,
    grace: Duration,
}

impl Default for EventPresence {
    fn default() -> Self {
        Self {
            streams: Mutex::default(),
            grace: RECONNECT_GRACE,
        }
    }
}

impl EventPresence {
    fn streams(&self) -> MutexGuard<'_, Streams> {
        self.streams.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Records an open stream. `abandoned` runs if, after this one closes, none is open for the
    /// whole grace period. It must be dropped inside a Tokio runtime.
    pub(crate) fn open<F>(self: &Arc<Self>, abandoned: F) -> OpenStream
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let mut streams = self.streams();
        streams.open += 1;
        streams.opened += 1;
        drop(streams);
        OpenStream {
            presence: self.clone(),
            abandoned: Some(Box::pin(abandoned)),
        }
    }
}

/// One open event stream; dropping it records the close.
pub(crate) struct OpenStream {
    presence: Arc<EventPresence>,
    abandoned: Option<std::pin::Pin<Box<dyn Future<Output = ()> + Send>>>,
}

impl Drop for OpenStream {
    fn drop(&mut self) {
        let presence = self.presence.clone();
        let opened = {
            let mut streams = presence.streams();
            streams.open -= 1;
            if streams.open > 0 {
                return;
            }
            streams.opened
        };
        let (Some(abandoned), Ok(runtime)) =
            (self.abandoned.take(), tokio::runtime::Handle::try_current())
        else {
            return;
        };
        runtime.spawn(async move {
            tokio::time::sleep(presence.grace).await;
            // A stream opened since then has its own say when it closes.
            let gone = {
                let streams = presence.streams();
                streams.open == 0 && streams.opened == opened
            };
            if gone {
                abandoned.await;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn counting(presence: &Arc<EventPresence>, abandoned: &Arc<AtomicUsize>) -> super::OpenStream {
        let abandoned = abandoned.clone();
        presence.open(async move {
            abandoned.fetch_add(1, Ordering::SeqCst);
        })
    }

    #[tokio::test(start_paused = true)]
    async fn the_last_stream_to_close_reports_it_after_the_grace_period() {
        let presence = Arc::new(EventPresence::default());
        let abandoned = Arc::new(AtomicUsize::new(0));
        let first = counting(&presence, &abandoned);
        let second = counting(&presence, &abandoned);

        drop(first);
        tokio::time::sleep(RECONNECT_GRACE * 2).await;
        assert_eq!(abandoned.load(Ordering::SeqCst), 0, "one is still open");

        drop(second);
        tokio::time::sleep(RECONNECT_GRACE / 2).await;
        assert_eq!(abandoned.load(Ordering::SeqCst), 0, "it may come back");
        tokio::time::sleep(RECONNECT_GRACE).await;
        assert_eq!(abandoned.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn reconnecting_within_the_grace_period_keeps_the_work() {
        let presence = Arc::new(EventPresence::default());
        let abandoned = Arc::new(AtomicUsize::new(0));

        drop(counting(&presence, &abandoned));
        let again = counting(&presence, &abandoned);
        tokio::time::sleep(RECONNECT_GRACE * 2).await;
        assert_eq!(abandoned.load(Ordering::SeqCst), 0);

        // Closed again just before the first close's timer would fire.
        drop(again);
        tokio::time::sleep(RECONNECT_GRACE / 2).await;
        assert_eq!(abandoned.load(Ordering::SeqCst), 0);
        tokio::time::sleep(RECONNECT_GRACE).await;
        assert_eq!(abandoned.load(Ordering::SeqCst), 1);
    }
}
