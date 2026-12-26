//! Who may work on the folder together. Writers work side by side; a tester waits until nobody
//! changes files and keeps it so; a reviewer only reads, so it waits for the writers and no longer.

use tokio::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

/// The folder's turns.
#[derive(Debug, Default)]
pub struct Turns {
    /// Held by writers together, or by one tester.
    files: RwLock<()>,
    /// Held by writers only: what a reviewer waits out.
    writers: RwLock<()>,
}

/// A writer's turn, until dropped.
#[derive(Debug)]
pub struct Writing<'a> {
    _files: RwLockReadGuard<'a, ()>,
    _writers: RwLockReadGuard<'a, ()>,
}

impl Turns {
    /// Waits for a tester to end.
    pub async fn write(&self) -> Writing<'_> {
        // The files first: a writer held back by a tester must not hold back a reviewer.
        let files = self.files.read().await;
        Writing {
            _files: files,
            _writers: self.writers.read().await,
        }
    }

    /// Waits until nobody writes or tests.
    pub async fn test(&self) -> RwLockWriteGuard<'_, ()> {
        self.files.write().await
    }

    /// Waits until nobody writes.
    pub async fn review(&self) {
        drop(self.writers.write().await);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    async fn waits<F: Future>(work: F) -> bool {
        tokio::time::timeout(Duration::from_millis(20), work)
            .await
            .is_err()
    }

    #[tokio::test]
    async fn a_reviewer_reads_while_a_tester_tests_and_both_wait_for_writers() {
        let turns = Turns::default();
        let writing = turns.write().await;
        assert!(!waits(turns.write()).await);
        assert!(waits(turns.test()).await);
        assert!(waits(turns.review()).await);
        drop(writing);

        let testing = turns.test().await;
        assert!(!waits(turns.review()).await);
        assert!(waits(turns.write()).await);
        drop(testing);

        // A fix that waits for the tester does not hold the reviewer back.
        let testing = turns.test().await;
        let fix = turns.write();
        tokio::pin!(fix);
        assert!(waits(&mut fix).await);
        assert!(!waits(turns.review()).await);
        drop(testing);
        assert!(!waits(fix).await);
    }
}
