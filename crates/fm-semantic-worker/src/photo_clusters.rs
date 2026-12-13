//! Clusters many photos: k-means with the silhouette-chosen `k` (the same fit as corpus themes),
//! one representative photo per cluster, and a 2D map position per photo (the corpus theme
//! map's PCA projection).
//!
//! The feature vector of a photo is `[image_weight * unit(image vector), extra...]`. The image
//! vector says what the picture shows; the caller supplies `extra` already weighted (the
//! application puts the tag bag-of-words and the scaled capture time there), so the worker stays
//! ignorant of tags and dates. Deterministic: no random numbers beyond the seeded k-means.
//!
//! Pure over `(vector id, vector)` pairs; the photo-vector service loads the stored vectors.

use std::collections::BTreeMap;

use tokio_util::sync::CancellationToken;

use crate::corpus_projection;
use crate::corpus_themes::fit_best_k;
use crate::kmeans;

/// Most photos clustered in one request.
pub const MAX_CLUSTER_PHOTOS: usize = 5_000;
/// Most k-means iterations per `k`.
pub const MAX_CLUSTER_ITERATIONS: usize = 100;

/// One clustering request over stored photo vectors.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PhotoClusterRequest {
    /// Opaque photo ids (at most [`MAX_CLUSTER_PHOTOS`]); ids without a stored vector are left out.
    pub photo_ids: Vec<String>,
    /// How the feature vectors are built.
    pub features: ClusterFeatures,
    /// Smallest `k` to try.
    pub min_clusters: usize,
    /// Largest `k` to try.
    pub max_clusters: usize,
    /// K-means iterations per `k`.
    pub max_iterations: usize,
    /// Deterministic seed.
    pub seed: u64,
}

/// Why clustering failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhotoClusterError {
    /// The request exceeds a bound or the vectors do not share one size.
    Invalid(&'static str),
    /// Cancellation was requested.
    Cancelled,
}

/// The clustering of a set of photos.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PhotoClusters {
    /// Cluster index (0-based, dense) per input photo, in input order.
    pub assignments: Vec<(String, u32)>,
    /// Vector id of each cluster's representative: the member nearest its centroid.
    pub representatives: Vec<String>,
    /// 2D map position per input photo (`[-1, 1]`), aligned with `assignments`.
    pub coordinates: Vec<(f32, f32)>,
}

/// How a photo's feature vector is built besides its image vector.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ClusterFeatures {
    /// Multiplier of the unit-length image vector (0 leaves the picture out).
    pub image_weight: f32,
    /// Extra, already weighted features per photo id. All rows must have one length; a photo
    /// without a row gets zeros.
    pub extras: BTreeMap<String, Vec<f32>>,
}

impl PhotoClusters {
    /// Number of clusters.
    #[must_use]
    pub fn clusters(&self) -> usize {
        self.representatives.len()
    }
}

/// Clusters `items` into `min_clusters..=max_clusters` clusters (clamped to `1..=len / 2`),
/// keeping the best silhouette. Image vectors are normalised first, so Euclidean k-means
/// approximates cosine similarity, then weighted and joined with the extras (see the module
/// docs). No items give no clusters.
///
/// # Errors
///
/// More than [`MAX_CLUSTER_PHOTOS`] items, vectors of different sizes, or cancellation.
pub fn cluster_vectors(
    items: Vec<(String, Vec<f32>)>,
    features: &ClusterFeatures,
    min_clusters: usize,
    max_clusters: usize,
    max_iterations: usize,
    seed: u64,
    cancellation: &CancellationToken,
) -> Result<PhotoClusters, PhotoClusterError> {
    if items.len() > MAX_CLUSTER_PHOTOS {
        return Err(PhotoClusterError::Invalid("too many photos to cluster"));
    }
    let Some(dimensions) = items.first().map(|(_, vector)| vector.len()) else {
        return Ok(PhotoClusters::default());
    };
    if dimensions == 0 || items.iter().any(|(_, vector)| vector.len() != dimensions) {
        return Err(PhotoClusterError::Invalid("vectors differ in size"));
    }
    let extra_len = features.extras.values().next().map_or(0, Vec::len);
    if features.extras.values().any(|row| row.len() != extra_len) {
        return Err(PhotoClusterError::Invalid("extra features differ in size"));
    }
    let (ids, vectors): (Vec<String>, Vec<Vec<f32>>) = items
        .into_iter()
        .map(|(id, vector)| {
            let mut feature: Vec<f32> = normalised(vector)
                .into_iter()
                .map(|value| value * features.image_weight)
                .collect();
            match features.extras.get(&id) {
                Some(row) => feature.extend_from_slice(row),
                None => feature.extend(std::iter::repeat_n(0.0, extra_len)),
            }
            (id, feature)
        })
        .unzip();
    let views = vectors.iter().map(Vec::as_slice).collect::<Vec<_>>();
    let maximum = max_clusters.min(views.len() / 2).max(1);
    let minimum = min_clusters.max(1).min(maximum);
    let iterations = max_iterations.clamp(1, MAX_CLUSTER_ITERATIONS);
    let result = fit_best_k(&views, minimum..=maximum, seed, iterations, cancellation)
        .map_err(|kmeans::Cancelled| PhotoClusterError::Cancelled)?
        .ok_or(PhotoClusterError::Invalid("no clustering"))?;

    // K-means can leave a cluster empty; number the non-empty ones densely by first member.
    let mut dense = vec![usize::MAX; result.centroids.len()];
    let mut representatives: Vec<(usize, f32)> = Vec::new();
    let mut assignments = Vec::with_capacity(ids.len());
    for (index, (id, cluster)) in ids.into_iter().zip(&result.assignments).enumerate() {
        if dense[*cluster] == usize::MAX {
            dense[*cluster] = representatives.len();
            representatives.push((index, f32::INFINITY));
        }
        let slot = dense[*cluster];
        let distance = kmeans::squared_distance(views[index], &result.centroids[*cluster]);
        if distance < representatives[slot].1 {
            representatives[slot] = (index, distance);
        }
        assignments.push((id, u32::try_from(slot).unwrap_or(u32::MAX)));
    }
    let representatives = representatives
        .into_iter()
        .map(|(index, _)| assignments[index].0.clone())
        .collect();
    let coordinates = corpus_projection::project_2d(&views);
    Ok(PhotoClusters {
        assignments,
        representatives,
        coordinates,
    })
}

fn normalised(mut vector: Vec<f32>) -> Vec<f32> {
    let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
    if norm > f32::EPSILON {
        for value in &mut vector {
            *value /= norm;
        }
    }
    vector
}

#[cfg(test)]
mod tests {
    use super::*;

    fn images_only() -> ClusterFeatures {
        ClusterFeatures {
            image_weight: 1.0,
            extras: BTreeMap::new(),
        }
    }

    fn blobs() -> Vec<(String, Vec<f32>)> {
        let mut items = Vec::new();
        for blob in 0..3_usize {
            for member in 0..10_usize {
                let mut vector = vec![0.0_f32; 8];
                vector[blob * 2] = 1.0;
                vector[blob * 2 + 1] = 0.5;
                // Small deterministic jitter on a different axis per member.
                vector[(member % 2) + 6 * usize::from(blob == 2)] += 0.01 * member as f32;
                items.push((format!("b{blob}-{member}"), vector));
            }
        }
        items
    }

    #[test]
    fn three_separated_blobs_give_three_clusters_with_member_representatives() {
        let result = cluster_vectors(
            blobs(),
            &images_only(),
            2,
            12,
            50,
            0,
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(result.clusters(), 3);
        assert_eq!(result.assignments.len(), 30);
        for blob in 0..3 {
            let prefix = format!("b{blob}-");
            let clusters: std::collections::BTreeSet<u32> = result
                .assignments
                .iter()
                .filter(|(id, _)| id.starts_with(&prefix))
                .map(|(_, cluster)| *cluster)
                .collect();
            assert_eq!(clusters.len(), 1, "blob {blob} split");
            let cluster = *clusters.first().unwrap() as usize;
            assert!(result.representatives[cluster].starts_with(&prefix));
        }
    }

    #[test]
    fn the_k_range_is_clamped_and_no_ids_give_no_clusters() {
        let empty = cluster_vectors(
            Vec::new(),
            &images_only(),
            2,
            12,
            20,
            0,
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(empty.clusters(), 0);
        assert!(empty.assignments.is_empty());
        let three = vec![
            ("a".to_owned(), vec![1.0, 0.0]),
            ("b".to_owned(), vec![0.9, 0.1]),
            ("c".to_owned(), vec![0.0, 1.0]),
        ];
        let result = cluster_vectors(
            three,
            &images_only(),
            2,
            12,
            20,
            0,
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(result.clusters(), 1);
        assert_eq!(result.assignments.len(), 3);
        assert!(result.assignments.iter().all(|(_, cluster)| *cluster == 0));
    }

    #[test]
    fn too_many_photos_are_rejected() {
        let items = vec![("x".to_owned(), vec![1.0]); MAX_CLUSTER_PHOTOS + 1];
        assert_eq!(
            cluster_vectors(
                items,
                &images_only(),
                2,
                4,
                10,
                0,
                &CancellationToken::new()
            ),
            Err(PhotoClusterError::Invalid("too many photos to cluster"))
        );
    }

    #[test]
    fn extras_split_photos_with_identical_pictures_and_every_photo_gets_a_position() {
        // Same picture, two "dates" far apart: only the extra feature can separate them.
        let items: Vec<(String, Vec<f32>)> = (0..12)
            .map(|index| (format!("p{index}"), vec![1.0, 0.0, 0.0]))
            .collect();
        let extras = (0..12)
            .map(|index| (format!("p{index}"), vec![if index < 6 { 0.0 } else { 1.0 }]))
            .collect();
        let features = ClusterFeatures {
            image_weight: 1.0,
            extras,
        };
        let result =
            cluster_vectors(items, &features, 2, 4, 50, 0, &CancellationToken::new()).unwrap();
        assert_eq!(result.clusters(), 2);
        assert_eq!(result.coordinates.len(), 12);
        let cluster_of = |id: &str| {
            result
                .assignments
                .iter()
                .find(|(name, _)| name == id)
                .unwrap()
                .1
        };
        assert_eq!(cluster_of("p0"), cluster_of("p5"));
        assert_eq!(cluster_of("p6"), cluster_of("p11"));
        assert_ne!(cluster_of("p0"), cluster_of("p6"));
        // Deterministic.
        let again = cluster_vectors(
            (0..12)
                .map(|index| (format!("p{index}"), vec![1.0, 0.0, 0.0]))
                .collect(),
            &features,
            2,
            4,
            50,
            0,
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(again, result);
    }

    #[test]
    fn extra_rows_of_different_sizes_are_rejected() {
        let features = ClusterFeatures {
            image_weight: 1.0,
            extras: BTreeMap::from([
                ("a".to_owned(), vec![1.0]),
                ("b".to_owned(), vec![1.0, 2.0]),
            ]),
        };
        let items = vec![("a".to_owned(), vec![1.0]), ("b".to_owned(), vec![1.0])];
        assert_eq!(
            cluster_vectors(items, &features, 1, 2, 5, 0, &CancellationToken::new()),
            Err(PhotoClusterError::Invalid("extra features differ in size"))
        );
    }
}
