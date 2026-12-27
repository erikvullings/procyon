//! Files that had no thumbnail, remembered for a while so a listing scrolled past them again
//! does not read and decode each of them once more.

use std::collections::{HashSet, VecDeque};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Failures remembered at once; the oldest go first.
const CAPACITY: usize = 4096;
/// How long one is believed: a failed read of a remote file may succeed later.
const LIFETIME: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
struct Entries {
    keys: HashSet<String>,
    /// The same keys, oldest first, with when each was added.
    order: VecDeque<(Instant, String)>,
}

impl Entries {
    fn drop_oldest(&mut self) {
        if let Some((_, key)) = self.order.pop_front() {
            self.keys.remove(&key);
        }
    }

    fn expire(&mut self, now: Instant) {
        while self
            .order
            .front()
            .is_some_and(|(added, _)| now.duration_since(*added) >= LIFETIME)
        {
            self.drop_oldest();
        }
    }
}

/// A bounded in-memory set of identity keys with no thumbnail.
#[derive(Default)]
pub(super) struct Failures(Mutex<Entries>);

impl Failures {
    fn entries(&self) -> MutexGuard<'_, Entries> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn contains(&self, key: &str) -> bool {
        self.contains_at(key, Instant::now())
    }

    pub(super) fn insert(&self, key: String) {
        self.insert_at(key, Instant::now());
    }

    pub(super) fn clear(&self) {
        *self.entries() = Entries::default();
    }

    fn contains_at(&self, key: &str, now: Instant) -> bool {
        let mut entries = self.entries();
        entries.expire(now);
        entries.keys.contains(key)
    }

    fn insert_at(&self, key: String, now: Instant) {
        let mut entries = self.entries();
        entries.expire(now);
        if !entries.keys.insert(key.clone()) {
            return;
        }
        entries.order.push_back((now, key));
        if entries.order.len() > CAPACITY {
            entries.drop_oldest();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_are_forgotten_with_age_and_beyond_the_capacity() {
        let failures = Failures::default();
        let start = Instant::now();
        for index in 0..=CAPACITY {
            failures.insert_at(index.to_string(), start);
        }
        assert!(!failures.contains_at("0", start), "the oldest made room");
        assert!(failures.contains_at("1", start));
        assert!(!failures.contains_at("1", start + LIFETIME));
    }
}
