//! Cancelling a request by id, for a transport that cannot drop it: an HTTP request stops when
//! its connection closes, a desktop command has to be told (task 0500).

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard, PoisonError};

use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// Cancellations remembered for requests that have not started yet (the two calls can arrive in
/// either order).
const REMEMBERED_EARLY: usize = 256;

#[derive(Default)]
struct Requests {
    active: HashMap<Uuid, CancellationToken>,
    early: VecDeque<Uuid>,
}

/// The requests that can still be cancelled.
#[derive(Default)]
pub(crate) struct CancellableRequests {
    requests: Mutex<Requests>,
}

/// Forgets a request however it ends, a dropped future included.
struct Forget<'a>(&'a CancellableRequests, Uuid);

impl Drop for Forget<'_> {
    fn drop(&mut self) {
        self.0.requests().active.remove(&self.1);
    }
}

impl CancellableRequests {
    fn requests(&self) -> MutexGuard<'_, Requests> {
        self.requests.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `work` under `id`; `None` when it was cancelled, which drops the work.
    pub(crate) async fn run<T>(&self, id: Uuid, work: impl Future<Output = T>) -> Option<T> {
        let token = CancellationToken::new();
        {
            let mut requests = self.requests();
            if let Some(at) = requests.early.iter().position(|early| *early == id) {
                requests.early.remove(at);
                return None;
            }
            requests.active.insert(id, token.clone());
        }
        let _forget = Forget(self, id);
        token.run_until_cancelled(work).await
    }

    /// Cancels the request `id`, now or as soon as it starts.
    pub(crate) fn cancel(&self, id: Uuid) {
        let mut requests = self.requests();
        match requests.active.get(&id) {
            Some(token) => token.cancel(),
            None => {
                if requests.early.len() >= REMEMBERED_EARLY {
                    requests.early.pop_front();
                }
                requests.early.push_back(id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[tokio::test]
    async fn cancelling_drops_the_running_work() {
        let requests = Arc::new(CancellableRequests::default());
        let id = Uuid::new_v4();
        let alive = Arc::new(());
        let running = tokio::spawn({
            let (requests, alive) = (Arc::clone(&requests), Arc::clone(&alive));
            async move {
                requests
                    .run(id, async move {
                        let _alive = alive;
                        std::future::pending::<()>().await;
                    })
                    .await
            }
        });
        while requests.requests().active.is_empty() {
            tokio::task::yield_now().await;
        }

        requests.cancel(id);

        assert_eq!(running.await.expect("join"), None);
        assert_eq!(Arc::strong_count(&alive), 1);
        assert!(requests.requests().active.is_empty());
    }

    #[tokio::test]
    async fn a_cancellation_that_arrives_first_stops_the_request_from_starting() {
        let requests = CancellableRequests::default();
        let id = Uuid::new_v4();
        requests.cancel(id);

        assert_eq!(requests.run(id, async { 1 }).await, None);
        assert_eq!(requests.run(id, async { 1 }).await, Some(1));
    }
}
