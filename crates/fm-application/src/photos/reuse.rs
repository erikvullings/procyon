//! The pure rules of caption reuse and of caption priority (task 0433).
//!
//! A burst or a series holds many near-identical photos, so one caption can serve them all. This
//! module decides, from the nearest neighbours of a photo, whether one of them lends its
//! description. It reads no index, calls no model and can be tuned offline.
//!
//! * A neighbour qualifies only when its similarity reaches [`ReuseRules::similarity`], it has a
//!   description that is not itself a reused one (reuse never chains: an error would otherwise
//!   spread over a whole library), and its time lies within [`ReuseRules::window`] of the
//!   photo's. A photo or neighbour of unknown time never qualifies: without a time the "same
//!   burst" cannot be told from a look-alike years apart.
//! * Of the qualifying neighbours the most similar wins, then the closest in time, then the
//!   smallest key.

use std::time::Duration;

/// Cosine similarity of two photo vectors above which they count as near-duplicates. High on
/// purpose: a wrong reused caption is worse than a model call. Not yet measured on a real
/// library (the harness is `tests/it/photo_tag_eval.rs`).
pub const DEFAULT_NEAR_DUPLICATE_SIMILARITY: f32 = 0.95;

/// What decides reuse.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReuseRules {
    /// Lowest similarity of a source.
    pub similarity: f32,
    /// Largest distance in time between the photo and its source.
    pub window: Duration,
}

impl ReuseRules {
    /// The default similarity with the person's window; a zero window disables reuse.
    #[must_use]
    pub const fn with_window(window: Duration) -> Self {
        Self {
            similarity: DEFAULT_NEAR_DUPLICATE_SIMILARITY,
            window,
        }
    }

    /// Whether reuse is switched off.
    #[must_use]
    pub const fn is_off(&self) -> bool {
        self.window.is_zero()
    }
}

/// One neighbour of a photo, as far as reuse cares.
#[derive(Debug, Clone, PartialEq)]
pub struct Neighbour<K> {
    /// What identifies the neighbour to the caller.
    pub key: K,
    /// Cosine similarity with the photo.
    pub similarity: f32,
    /// Its time in milliseconds since the epoch, when known.
    pub at_ms: Option<i64>,
    /// Whether it has a description that may be copied: from XMP or the model, not reused.
    pub has_original_description: bool,
}

/// The neighbour to copy the description from, if any.
#[must_use]
pub fn choose_source<'a, K: Ord>(
    own_at_ms: Option<i64>,
    neighbours: &'a [Neighbour<K>],
    rules: &ReuseRules,
) -> Option<&'a Neighbour<K>> {
    if rules.is_off() {
        return None;
    }
    let own = own_at_ms?;
    let window_ms = i64::try_from(rules.window.as_millis()).unwrap_or(i64::MAX);
    neighbours
        .iter()
        .filter(|neighbour| {
            neighbour.has_original_description
                && neighbour.similarity >= rules.similarity
                && neighbour
                    .at_ms
                    .is_some_and(|at| at.abs_diff(own) <= window_ms.unsigned_abs())
        })
        .min_by(|a, b| {
            let distance = |n: &Neighbour<K>| n.at_ms.map_or(u64::MAX, |at| at.abs_diff(own));
            b.similarity
                .total_cmp(&a.similarity)
                .then_with(|| distance(a).cmp(&distance(b)))
                .then_with(|| a.key.cmp(&b.key))
        })
}

/// How early a photo is captioned; smaller goes first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CaptionPriority {
    /// A favourite, or one the person opened or searched for.
    Wanted,
    /// Not a near-duplicate of anything: it needs its own caption.
    Unique,
    /// A near-duplicate: probably served by a neighbour's caption.
    Duplicate,
}

/// The priority of a photo for the caption phase.
#[must_use]
pub const fn caption_priority(
    favourite: bool,
    of_interest: bool,
    near_duplicate: bool,
) -> CaptionPriority {
    if favourite || of_interest {
        CaptionPriority::Wanted
    } else if near_duplicate {
        CaptionPriority::Duplicate
    } else {
        CaptionPriority::Unique
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: i64 = 60_000;

    fn rules() -> ReuseRules {
        ReuseRules::with_window(Duration::from_secs(30 * 60))
    }

    fn near(
        key: &'static str,
        similarity: f32,
        at_min: Option<i64>,
        original: bool,
    ) -> Neighbour<&'static str> {
        Neighbour {
            key,
            similarity,
            at_ms: at_min.map(|minutes| minutes * MINUTE),
            has_original_description: original,
        }
    }

    #[test]
    fn the_most_similar_qualifying_neighbour_wins() {
        let candidates = [
            near("a", 0.96, Some(1), true),
            near("b", 0.99, Some(2), true),
            near("c", 0.995, Some(2), false),
        ];

        let chosen = choose_source(Some(0), &candidates, &rules());

        assert_eq!(
            chosen.map(|n| n.key),
            Some("b"),
            "c has no original description"
        );
    }

    #[test]
    fn a_tie_goes_to_the_closest_in_time_then_the_smaller_key() {
        let candidates = [
            near("far", 0.97, Some(20), true),
            near("close", 0.97, Some(2), true),
            near("close-too", 0.97, Some(-2), true),
        ];

        assert_eq!(
            choose_source(Some(0), &candidates, &rules()).map(|n| n.key),
            Some("close")
        );
    }

    #[test]
    fn below_the_threshold_outside_the_window_or_of_unknown_time_nothing_qualifies() {
        let rules = rules();

        assert!(choose_source(Some(0), &[near("x", 0.94, Some(1), true)], &rules).is_none());
        assert!(choose_source(Some(0), &[near("x", 0.99, Some(31), true)], &rules).is_none());
        assert!(choose_source(Some(0), &[near("x", 0.99, None, true)], &rules).is_none());
        assert!(choose_source(None, &[near("x", 0.99, Some(1), true)], &rules).is_none());
        assert!(choose_source(Some(0), &[near("x", 0.99, Some(30), true)], &rules).is_some());
    }

    #[test]
    fn a_zero_window_switches_reuse_off() {
        let off = ReuseRules::with_window(Duration::ZERO);

        assert!(off.is_off());
        assert!(choose_source(Some(0), &[near("x", 0.99, Some(0), true)], &off).is_none());
    }

    #[test]
    fn wanted_photos_go_first_then_unique_ones_then_duplicates() {
        assert!(caption_priority(true, false, true) < caption_priority(false, false, false));
        assert!(caption_priority(false, true, true) < caption_priority(false, false, false));
        assert!(caption_priority(false, false, false) < caption_priority(false, false, true));
        let mut all = [
            caption_priority(false, false, true),
            caption_priority(false, false, false),
            caption_priority(true, false, false),
        ];
        all.sort();
        assert_eq!(
            all,
            [
                CaptionPriority::Wanted,
                CaptionPriority::Unique,
                CaptionPriority::Duplicate
            ]
        );
    }
}
