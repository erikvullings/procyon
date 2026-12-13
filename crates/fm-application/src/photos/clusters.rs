//! The feature vectors behind "group my photos" (the photo cluster map).
//!
//! Each photo is described by three parts, concatenated, then clustered together by the worker
//! (k-means, `k` chosen by silhouette, see `fm-semantic-worker::photo_clusters`):
//!
//! * **image**: its stored image vector, scaled to unit length and multiplied by `image_weight`
//!   (done in the worker, which owns the vectors);
//! * **tags**: a bag of words over the [`MAX_TAG_FEATURES`] most common tags of the selection
//!   (1 where the photo has the tag, else 0), scaled to unit length and multiplied by
//!   `tag_weight`, so a photo with many tags does not outweigh one with few;
//! * **time**: the capture time scaled linearly to `0..1` between the earliest and latest photo of
//!   the selection and multiplied by `time_weight`, so nearby dates are close and the whole span
//!   counts as one unit of distance. Photos without a time sit at `0.5`, neutral.
//!
//! * **location**: the GPS position as a 3D unit vector on the sphere (`cos lat cos lon`,
//!   `cos lat sin lon`, `sin lat`) times `location_weight`, so distance is continuous across the
//!   antimeridian and at the poles, and no city names are needed. A photo without GPS gets the
//!   zero vector: it is invented no place, and it is equally far (1.0 times the weight) from every
//!   located photo, so it neither joins nor avoids any place.
//!
//! A weight of 0 leaves that part out. Everything is deterministic: tag order is by count, then
//! name, and the photos are taken in location order.

use std::collections::{BTreeMap, BTreeSet};

use fm_domain::Location;

use super::model::PhotoPlace;
use super::store::vector_id;

/// Most tag dimensions in the feature vector.
pub(crate) const MAX_TAG_FEATURES: usize = 48;
/// Largest accepted weight.
const MAX_WEIGHT: f32 = 4.0;

/// What the index knows of one photo that clustering uses.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ClusterPhoto {
    pub(crate) location: Location,
    pub(crate) tags: Vec<String>,
    pub(crate) taken_at_ms: Option<i64>,
    pub(crate) place: Option<PhotoPlace>,
}

/// How much each part of the feature vector counts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ClusterWeights {
    pub(crate) image: f32,
    pub(crate) tag: f32,
    pub(crate) time: f32,
    pub(crate) location: f32,
}

impl ClusterWeights {
    /// Clamps each weight to `0..=4` (non-finite counts as 0); all zero falls back to the image
    /// alone, because there must be something to compare.
    pub(crate) fn sanitised(image: f32, tag: f32, time: f32, location: f32) -> Self {
        let clean = |weight: f32| {
            if weight.is_finite() {
                weight.clamp(0.0, MAX_WEIGHT)
            } else {
                0.0
            }
        };
        let weights = Self {
            image: clean(image),
            tag: clean(tag),
            time: clean(time),
            location: clean(location),
        };
        if weights.image + weights.tag + weights.time + weights.location > 0.0 {
            weights
        } else {
            Self {
                image: 1.0,
                ..weights
            }
        }
    }
}

fn normalised_tag(tag: &str) -> String {
    tag.trim().to_lowercase()
}

/// The tag dimensions: the most common tags of the selection, most common first.
fn tag_vocabulary(photos: &[ClusterPhoto]) -> Vec<String> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for photo in photos {
        let own: BTreeSet<String> = photo
            .tags
            .iter()
            .map(|tag| normalised_tag(tag))
            .filter(|tag| !tag.is_empty())
            .collect();
        for tag in own {
            *counts.entry(tag).or_default() += 1;
        }
    }
    let mut ranked: Vec<(String, usize)> = counts.into_iter().collect();
    // `BTreeMap` order is by name, and the sort is stable: ties stay alphabetical.
    ranked.sort_by_key(|entry| std::cmp::Reverse(entry.1));
    ranked
        .into_iter()
        .take(MAX_TAG_FEATURES)
        .map(|(tag, _)| tag)
        .collect()
}

/// The non-image features per photo, keyed by the photo's vector id, all rows of one length.
pub(crate) fn extra_features(
    photos: &[ClusterPhoto],
    weights: ClusterWeights,
) -> Vec<(String, Vec<f32>)> {
    let vocabulary = if weights.tag > 0.0 {
        tag_vocabulary(photos)
    } else {
        Vec::new()
    };
    let times = photos.iter().filter_map(|photo| photo.taken_at_ms);
    let earliest = times.clone().min();
    let latest = times.max();
    photos
        .iter()
        .map(|photo| {
            let own: BTreeSet<String> = photo.tags.iter().map(|tag| normalised_tag(tag)).collect();
            let present: Vec<f32> = vocabulary
                .iter()
                .map(|tag| if own.contains(tag) { 1.0 } else { 0.0 })
                .collect();
            let length = present.iter().sum::<f32>().sqrt();
            let mut row: Vec<f32> = present
                .into_iter()
                .map(|value| {
                    if length > 0.0 {
                        value / length * weights.tag
                    } else {
                        0.0
                    }
                })
                .collect();
            if weights.time > 0.0 {
                row.push(weights.time * scaled_time(photo.taken_at_ms, earliest, latest));
            }
            if weights.location > 0.0 {
                row.extend(location_vector(photo.place).map(|axis| axis * weights.location));
            }
            (vector_id(&photo.location), row)
        })
        .collect()
}

/// The unit vector of a position on the sphere; zeros when the photo has no position.
#[allow(clippy::cast_possible_truncation)]
fn location_vector(place: Option<PhotoPlace>) -> [f32; 3] {
    let Some(place) = place else {
        return [0.0; 3];
    };
    let (latitude, longitude) = (place.latitude.to_radians(), place.longitude.to_radians());
    [
        (latitude.cos() * longitude.cos()) as f32,
        (latitude.cos() * longitude.sin()) as f32,
        latitude.sin() as f32,
    ]
}

#[allow(clippy::cast_precision_loss)]
fn scaled_time(at_ms: Option<i64>, earliest: Option<i64>, latest: Option<i64>) -> f32 {
    match (at_ms, earliest, latest) {
        (Some(at), Some(first), Some(last)) if last > first => {
            ((at - first) as f64 / (last - first) as f64) as f32
        }
        _ => 0.5,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::photos::test_support::local;

    fn photo(name: &str, tags: &[&str], at: Option<i64>) -> ClusterPhoto {
        ClusterPhoto {
            place: None,
            location: local(&std::env::temp_dir().join(name)),
            tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
            taken_at_ms: at,
        }
    }

    #[test]
    fn weights_are_clamped_and_never_all_zero() {
        let weights = ClusterWeights::sanitised(f32::NAN, 9.0, -1.0, 0.0);
        assert_eq!((weights.image, weights.tag, weights.time), (0.0, 4.0, 0.0));
        let fallback = ClusterWeights::sanitised(0.0, 0.0, 0.0, 0.0);
        assert_eq!(fallback.image, 1.0);
    }

    #[test]
    fn tags_are_a_unit_bag_of_words_and_time_is_scaled_over_the_selection() {
        let photos = [
            photo("a.jpg", &["Beach", "sea"], Some(0)),
            photo("b.jpg", &["beach"], Some(1_000)),
            photo("c.jpg", &[], None),
        ];
        let rows = extra_features(
            &photos,
            ClusterWeights {
                image: 1.0,
                tag: 2.0,
                time: 0.5,
                location: 0.0,
            },
        );
        // Vocabulary: "beach" (2 photos), then "sea".
        assert_eq!(rows.len(), 3);
        let a = &rows[0].1;
        let b = &rows[1].1;
        let c = &rows[2].1;
        assert_eq!(a.len(), 3);
        let unit = 2.0 / 2.0_f32.sqrt();
        assert!((a[0] - unit).abs() < 1e-6 && (a[1] - unit).abs() < 1e-6);
        assert!((b[0] - 2.0).abs() < 1e-6 && b[1] == 0.0);
        assert_eq!((a[2], b[2], c[2]), (0.0, 0.5, 0.25));
        assert_eq!(&c[..2], &[0.0, 0.0]);
        assert_eq!(rows[0].0, vector_id(&photos[0].location));
    }

    #[test]
    fn a_zero_weight_leaves_the_part_out_and_equal_times_are_neutral() {
        let photos = [
            photo("a.jpg", &["x"], Some(5)),
            photo("b.jpg", &["x"], Some(5)),
        ];
        let rows = extra_features(
            &photos,
            ClusterWeights {
                image: 1.0,
                tag: 0.0,
                time: 1.0,
                location: 0.0,
            },
        );
        assert!(rows.iter().all(|(_, row)| row == &[0.5]));
    }

    #[test]
    fn places_are_unit_vectors_continuous_over_the_antimeridian_and_missing_ones_stay_zero() {
        let at = |latitude, longitude| PhotoPlace {
            latitude,
            longitude,
        };
        let mut west = photo("w.jpg", &[], None);
        west.place = Some(at(10.0, 179.9));
        let mut east = photo("e.jpg", &[], None);
        east.place = Some(at(10.0, -179.9));
        let mut far = photo("f.jpg", &[], None);
        far.place = Some(at(-60.0, 0.0));
        let none = photo("n.jpg", &[], None);
        let rows = extra_features(
            &[west, east, far, none],
            ClusterWeights {
                image: 1.0,
                tag: 0.0,
                time: 0.0,
                location: 2.0,
            },
        );
        let distance = |a: &[f32], b: &[f32]| {
            a.iter()
                .zip(b)
                .map(|(x, y)| (x - y).powi(2))
                .sum::<f32>()
                .sqrt()
        };
        assert!(rows.iter().all(|(_, row)| row.len() == 3));
        // 0.2 degrees apart across the antimeridian: close; the other hemisphere: far.
        assert!(distance(&rows[0].1, &rows[1].1) < 0.05);
        assert!(distance(&rows[0].1, &rows[2].1) > 2.0);
        // Length is the weight for a located photo; no position is the zero vector.
        let length = |row: &[f32]| row.iter().map(|v| v * v).sum::<f32>().sqrt();
        assert!((length(&rows[0].1) - 2.0).abs() < 1e-5);
        assert_eq!(rows[3].1, vec![0.0, 0.0, 0.0]);
    }
}
