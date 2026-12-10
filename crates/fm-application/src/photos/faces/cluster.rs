//! Incremental, deterministic face clustering (task 0427).
//!
//! The planner is pure: it gets the neighbour lists the worker's Zvec queries returned and the
//! current cluster of each face, and answers which unassigned faces start new clusters and which
//! join existing ones. The rules:
//!
//! * An edge joins two faces when they are **mutual** nearest neighbours (each is within the
//!   other's top-k) and their similarity reaches the threshold.
//! * Connected components of that graph (union-find) are candidate people.
//! * A component with no cluster yet becomes a new cluster. A component that touches existing
//!   clusters attaches its unassigned faces to one of them: a named cluster before an unnamed one,
//!   then the one with most members in the component, then the lowest id. Faces already in a
//!   cluster never move and clusters are never merged automatically: merging is the person's call.
//!
//! Face ids are sorted before anything is decided, so the result does not depend on the order the
//! photos or neighbour lists arrived in.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::ClusterId;

/// Neighbours asked of the worker per face.
pub const NEIGHBOURS_PER_FACE: usize = 8;
/// Cosine similarity at which two ArcFace-type vectors count as the same person.
pub const MIN_SIMILARITY: f64 = 0.45;

/// What the planner knows about one face.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FaceState {
    /// The cluster it is in, if any.
    pub cluster: Option<ClusterId>,
}

/// What to store.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ClusterPlan {
    /// Groups of unassigned faces that each start a cluster (sorted).
    pub new_clusters: Vec<Vec<String>>,
    /// Unassigned faces that join an existing cluster.
    pub joins: Vec<(ClusterId, String)>,
}

struct UnionFind {
    parent: Vec<usize>,
}

impl UnionFind {
    fn new(size: usize) -> Self {
        Self {
            parent: (0..size).collect(),
        }
    }

    fn find(&mut self, node: usize) -> usize {
        let mut root = node;
        while self.parent[root] != root {
            root = self.parent[root];
        }
        let mut current = node;
        while self.parent[current] != root {
            let next = self.parent[current];
            self.parent[current] = root;
            current = next;
        }
        root
    }

    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            // The smaller index stays the root: deterministic.
            let (low, high) = if a < b { (a, b) } else { (b, a) };
            self.parent[high] = low;
        }
    }
}

/// Plans the assignment of the `batch` faces (and any other unassigned face the graph reaches).
///
/// `neighbours` maps a face id to its neighbours `(id, similarity)`, best first, at most
/// [`NEIGHBOURS_PER_FACE`] of them; `states` has an entry for every face that exists and is not
/// rejected (neighbours missing from it are ignored: they were deleted or rejected); `named`
/// lists the clusters that carry a name.
#[must_use]
pub fn plan_clusters(
    batch: &[String],
    neighbours: &HashMap<String, Vec<(String, f64)>>,
    states: &HashMap<String, FaceState>,
    named: &BTreeSet<ClusterId>,
    min_similarity: f64,
) -> ClusterPlan {
    // The nodes: the batch plus every face an edge reaches.
    let mut nodes: BTreeSet<&str> = BTreeSet::new();
    for id in batch {
        if states.contains_key(id) {
            nodes.insert(id);
        }
    }
    let mut edges: Vec<(&str, &str)> = Vec::new();
    for id in batch {
        if !states.contains_key(id) {
            continue;
        }
        for (other, similarity) in neighbours.get(id).map(Vec::as_slice).unwrap_or_default() {
            if *similarity < min_similarity || other == id || !states.contains_key(other) {
                continue;
            }
            let mutual = neighbours
                .get(other)
                .is_some_and(|list| list.iter().any(|(back, _)| back == id));
            if mutual {
                nodes.insert(other);
                edges.push((id, other));
            }
        }
    }
    let ordered: Vec<&str> = nodes.into_iter().collect();
    let index: HashMap<&str, usize> = ordered.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    let mut components = UnionFind::new(ordered.len());
    for (a, b) in edges {
        components.union(index[a], index[b]);
    }
    let mut groups: BTreeMap<usize, Vec<&str>> = BTreeMap::new();
    for (position, id) in ordered.iter().enumerate() {
        groups
            .entry(components.find(position))
            .or_default()
            .push(id);
    }

    let mut plan = ClusterPlan::default();
    for members in groups.into_values() {
        let unassigned: Vec<&str> = members
            .iter()
            .copied()
            .filter(|id| states[*id].cluster.is_none())
            .collect();
        if unassigned.is_empty() {
            continue;
        }
        let mut counts: BTreeMap<ClusterId, usize> = BTreeMap::new();
        for id in &members {
            if let Some(cluster) = states[*id].cluster {
                *counts.entry(cluster).or_default() += 1;
            }
        }
        // Named clusters first, then the biggest presence, then the lowest id.
        let anchor = counts
            .iter()
            .max_by(|a, b| {
                named
                    .contains(a.0)
                    .cmp(&named.contains(b.0))
                    .then(a.1.cmp(b.1))
                    .then(b.0.cmp(a.0))
            })
            .map(|(cluster, _)| *cluster);
        match anchor {
            Some(cluster) => {
                for id in unassigned {
                    plan.joins.push((cluster, id.to_owned()));
                }
            }
            None => plan
                .new_clusters
                .push(unassigned.into_iter().map(str::to_owned).collect()),
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn states(entries: &[(&str, Option<i64>)]) -> HashMap<String, FaceState> {
        entries
            .iter()
            .map(|(id, cluster)| {
                (
                    (*id).to_owned(),
                    FaceState {
                        cluster: cluster.map(ClusterId),
                    },
                )
            })
            .collect()
    }

    fn lists(entries: &[(&str, &[(&str, f64)])]) -> HashMap<String, Vec<(String, f64)>> {
        entries
            .iter()
            .map(|(id, list)| {
                (
                    (*id).to_owned(),
                    list.iter().map(|(o, s)| ((*o).to_owned(), *s)).collect(),
                )
            })
            .collect()
    }

    fn ids(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| (*v).to_owned()).collect()
    }

    #[test]
    fn mutual_neighbours_above_the_threshold_form_one_new_cluster() {
        let plan = plan_clusters(
            &ids(&["c", "a", "b"]),
            &lists(&[
                ("a", &[("b", 0.9), ("c", 0.8)]),
                ("b", &[("a", 0.9), ("c", 0.7)]),
                ("c", &[("a", 0.8), ("b", 0.7)]),
            ]),
            &states(&[("a", None), ("b", None), ("c", None)]),
            &BTreeSet::new(),
            MIN_SIMILARITY,
        );
        assert_eq!(plan.new_clusters, vec![ids(&["a", "b", "c"])]);
        assert!(plan.joins.is_empty());
    }

    #[test]
    fn a_one_sided_neighbour_or_a_weak_edge_does_not_join() {
        // b lists a, but a does not list b (not mutual); c is mutual but below the threshold.
        let plan = plan_clusters(
            &ids(&["a", "b", "c"]),
            &lists(&[
                ("a", &[("c", 0.30)]),
                ("b", &[("a", 0.9)]),
                ("c", &[("a", 0.30)]),
            ]),
            &states(&[("a", None), ("b", None), ("c", None)]),
            &BTreeSet::new(),
            MIN_SIMILARITY,
        );
        assert_eq!(
            plan.new_clusters,
            vec![ids(&["a"]), ids(&["b"]), ids(&["c"])]
        );
    }

    #[test]
    fn the_result_does_not_depend_on_the_order_of_the_batch_or_the_lists() {
        let neighbours = lists(&[
            ("a", &[("b", 0.9)]),
            ("b", &[("a", 0.9)]),
            ("c", &[("d", 0.8)]),
            ("d", &[("c", 0.8)]),
        ]);
        let state = states(&[("a", None), ("b", None), ("c", None), ("d", None)]);
        let forward = plan_clusters(
            &ids(&["a", "b", "c", "d"]),
            &neighbours,
            &state,
            &BTreeSet::new(),
            0.4,
        );
        let shuffled = plan_clusters(
            &ids(&["d", "b", "c", "a"]),
            &neighbours,
            &state,
            &BTreeSet::new(),
            0.4,
        );
        assert_eq!(forward, shuffled);
        assert_eq!(
            forward.new_clusters,
            vec![ids(&["a", "b"]), ids(&["c", "d"])]
        );
    }

    #[test]
    fn a_new_face_joins_the_cluster_of_its_neighbours_and_never_merges_two_clusters() {
        // x is mutual with a (cluster 1) and with b (cluster 2): it joins one, the clusters stay.
        let plan = plan_clusters(
            &ids(&["x"]),
            &lists(&[
                ("x", &[("a", 0.8), ("b", 0.7)]),
                ("a", &[("x", 0.8)]),
                ("b", &[("x", 0.7)]),
            ]),
            &states(&[("x", None), ("a", Some(1)), ("b", Some(2))]),
            &BTreeSet::new(),
            MIN_SIMILARITY,
        );
        assert!(plan.new_clusters.is_empty());
        // Equal presence, neither named: the lowest cluster id wins.
        assert_eq!(plan.joins, vec![(ClusterId(1), "x".to_owned())]);
    }

    #[test]
    fn a_named_cluster_anchors_the_component() {
        let plan = plan_clusters(
            &ids(&["x"]),
            &lists(&[
                ("x", &[("a", 0.8), ("b", 0.7)]),
                ("a", &[("x", 0.8)]),
                ("b", &[("x", 0.7)]),
            ]),
            &states(&[("x", None), ("a", Some(1)), ("b", Some(2))]),
            &BTreeSet::from([ClusterId(2)]),
            MIN_SIMILARITY,
        );
        assert_eq!(plan.joins, vec![(ClusterId(2), "x".to_owned())]);
    }

    #[test]
    fn deleted_or_rejected_neighbours_and_assigned_faces_are_left_alone() {
        // `gone` is not in the states (deleted or rejected); a is already assigned.
        let plan = plan_clusters(
            &ids(&["a", "x"]),
            &lists(&[
                ("a", &[("gone", 0.9)]),
                ("x", &[("gone", 0.9)]),
                ("gone", &[("a", 0.9), ("x", 0.9)]),
            ]),
            &states(&[("a", Some(1)), ("x", None)]),
            &BTreeSet::new(),
            MIN_SIMILARITY,
        );
        assert_eq!(plan.new_clusters, vec![ids(&["x"])]);
        assert!(plan.joins.is_empty());
    }
}
