//! Turning a provider change feed into the folders a photo job has to look at again (task 0425).
//!
//! A feed names items by id. Its pages may arrive in any order (a child before its folder, a
//! deletion before an addition), and OneDrive personal gives a parent's id, not its path. The
//! planner therefore merges the whole batch first (a present item beats a deletion of the same
//! id, whatever the order) and only then rebuilds paths from the saved folder map; it never
//! depends on the order of `items`.
//!
//! It does not trust the feed for photo data: it only decides *which folders to list again*
//! (the normal listing code then sees photos, sidecars, keys and vanished photos exactly as in a
//! full walk). A deleted or moved-away folder is removed from the index. A renamed or moved
//! folder is a delete plus an add for now (task 0432 re-keys renames).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use fm_domain::Location;
use fm_vfs::ChangedItem;

use super::store::DeltaFolder;

/// Longest folder chain followed when rebuilding a path (a guard against corrupt cycles).
const MAX_DEPTH: usize = 512;

/// What a batch of changes asks of the job.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct DeltaPlan {
    /// Folders whose index data must go (deleted, or moved away from this place).
    pub remove: Vec<Location>,
    /// Folders to walk with their whole subtree (new, or moved here), with their item id.
    pub walk: Vec<(Location, String)>,
    /// Folders to list again without descending (a photo or sidecar changed inside them).
    pub relist: Vec<(Location, String)>,
    /// The folder map after the batch (reachable folders only).
    pub folders: Vec<DeltaFolder>,
    /// Some item could not be placed (its folder chain is unknown): the caller must walk the
    /// whole root instead of trusting the plan.
    pub incomplete: bool,
}

/// Plans the work for `items`, given the folder map saved by the last run and a lookup of the
/// indexed photos made from an item id (for deletions, which name only an id).
pub(crate) fn plan_changes(
    root: &Location,
    root_id: &str,
    known: &[DeltaFolder],
    items: &[ChangedItem],
    photo_locations: &dyn Fn(&str) -> Vec<Location>,
) -> DeltaPlan {
    // 1. Merge by id: present beats deleted; among present entries the later one wins.
    let mut present: BTreeMap<&str, &ChangedItem> = BTreeMap::new();
    let mut deleted: BTreeSet<&str> = BTreeSet::new();
    for item in items {
        if item.deleted {
            deleted.insert(item.id.as_str());
        } else {
            present.insert(item.id.as_str(), item);
        }
    }
    deleted.retain(|id| !present.contains_key(id));

    // 2. The folder map before and after.
    let before: HashMap<String, FolderEntry> = known
        .iter()
        .map(|folder| (folder.id.clone(), FolderEntry::from(folder)))
        .collect();
    let mut after = before.clone();
    for id in &deleted {
        after.remove(*id);
    }
    for item in present.values().filter(|item| item.is_folder) {
        if item.id == root_id {
            continue;
        }
        let name = item.name.clone().unwrap_or_default();
        after.insert(
            item.id.clone(),
            FolderEntry {
                parent_id: item.parent_id.clone(),
                name,
            },
        );
    }

    let mut plan = DeltaPlan::default();
    let mut remove: BTreeSet<String> = BTreeSet::new();
    let mut remove_order: Vec<Location> = Vec::new();
    let mut walk: BTreeMap<String, (Location, String)> = BTreeMap::new();
    let mut relist: BTreeMap<String, (Location, String)> = BTreeMap::new();
    let mut add_remove = |location: Location, remove: &mut BTreeSet<String>| {
        if remove.insert(location.uri.clone()) {
            remove_order.push(location);
        }
    };

    // 3. Deletions.
    for id in &deleted {
        if let Some(old) = locate(root, root_id, id, &before) {
            add_remove(old, &mut remove);
            continue;
        }
        // A file (or a folder the map never knew): its photos live where the index says; list
        // their folders again and the listing's pruning drops what vanished.
        for photo in photo_locations(id) {
            if let Ok(Some(parent)) = photo.parent()
                && let Some(parent_id) = folder_id_of(root, root_id, &parent, &after)
            {
                relist.insert(parent.uri.clone(), (parent, parent_id));
            }
        }
    }

    // 4. Present items.
    for item in present.values() {
        if item.is_folder {
            if item.id == root_id {
                relist.insert(root.uri.clone(), (root.clone(), root_id.to_owned()));
                continue;
            }
            let Some(new) = locate(root, root_id, &item.id, &after) else {
                plan.incomplete = true;
                continue;
            };
            match locate(root, root_id, &item.id, &before) {
                None => {
                    walk.insert(new.uri.clone(), (new, item.id.clone()));
                }
                Some(old) if old != new => {
                    add_remove(old, &mut remove);
                    walk.insert(new.uri.clone(), (new, item.id.clone()));
                }
                Some(_) => {
                    relist.insert(new.uri.clone(), (new, item.id.clone()));
                }
            }
        } else {
            // A changed file: its folder, and the folders its indexed photos were in (a move).
            match item.parent_id.as_deref().and_then(|parent_id| {
                locate(root, root_id, parent_id, &after).map(|l| (l, parent_id))
            }) {
                Some((folder, parent_id)) => {
                    relist.insert(folder.uri.clone(), (folder, parent_id.to_owned()));
                }
                None => plan.incomplete = true,
            }
            for photo in photo_locations(&item.id) {
                if let Ok(Some(parent)) = photo.parent()
                    && let Some(parent_id) = folder_id_of(root, root_id, &parent, &after)
                {
                    relist.insert(parent.uri.clone(), (parent, parent_id));
                }
            }
        }
    }

    // A walk covers its whole subtree: nothing at or below it is listed separately, and a
    // walk inside another walk is redundant. Nothing is listed inside a removed folder.
    let walked: Vec<String> = walk.keys().cloned().collect();
    walk.retain(|uri, _| {
        !walked
            .iter()
            .any(|other| other != uri && is_same_or_below(uri, other))
    });
    relist.retain(|uri, _| {
        !walked.iter().any(|other| is_same_or_below(uri, other))
            && !remove_order
                .iter()
                .any(|gone| is_same_or_below(uri, &gone.uri))
    });

    // 5. The folder map after the batch keeps only folders whose chain reaches the root.
    let mut folders: Vec<DeltaFolder> = after
        .iter()
        .filter(|(id, _)| locate(root, root_id, id, &after).is_some())
        .map(|(id, entry)| DeltaFolder {
            id: id.clone(),
            parent_id: entry.parent_id.clone(),
            name: entry.name.clone(),
        })
        .collect();
    folders.sort_by(|a, b| a.id.cmp(&b.id));

    plan.remove = remove_order;
    plan.walk = walk.into_values().collect();
    plan.relist = relist.into_values().collect();
    plan.folders = folders;
    plan
}

#[derive(Debug, Clone)]
struct FolderEntry {
    parent_id: Option<String>,
    name: String,
}

impl From<&DeltaFolder> for FolderEntry {
    fn from(folder: &DeltaFolder) -> Self {
        Self {
            parent_id: folder.parent_id.clone(),
            name: folder.name.clone(),
        }
    }
}

/// The location of folder `id` by climbing the map to the root; `None` when the chain is
/// broken or looped.
fn locate(
    root: &Location,
    root_id: &str,
    id: &str,
    map: &HashMap<String, FolderEntry>,
) -> Option<Location> {
    let mut names: Vec<&str> = Vec::new();
    let mut current = id;
    for _ in 0..MAX_DEPTH {
        if current == root_id {
            let mut location = root.clone();
            for name in names.iter().rev() {
                location = location.join(name).ok()?;
            }
            return Some(location);
        }
        let entry = map.get(current)?;
        names.push(entry.name.as_str());
        current = entry.parent_id.as_deref()?;
    }
    None
}

/// The item id of the folder at `location`, by matching it against the map.
fn folder_id_of(
    root: &Location,
    root_id: &str,
    location: &Location,
    map: &HashMap<String, FolderEntry>,
) -> Option<String> {
    if location == root {
        return Some(root_id.to_owned());
    }
    map.keys()
        .find(|id| locate(root, root_id, id, map).as_ref() == Some(location))
        .cloned()
}

fn is_same_or_below(uri: &str, ancestor: &str) -> bool {
    uri == ancestor
        || uri
            .strip_prefix(ancestor)
            .is_some_and(|rest| rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> Location {
        crate::photos::test_support::onedrive("Photos")
    }

    fn at(path: &str) -> Location {
        crate::photos::test_support::onedrive(&format!("Photos/{path}"))
    }

    fn folder(id: &str, parent: &str, name: &str) -> DeltaFolder {
        DeltaFolder {
            id: id.to_owned(),
            parent_id: Some(parent.to_owned()),
            name: name.to_owned(),
        }
    }

    fn item(id: &str, parent: &str, name: &str, is_folder: bool) -> ChangedItem {
        ChangedItem {
            id: id.to_owned(),
            parent_id: Some(parent.to_owned()),
            name: Some(name.to_owned()),
            is_folder,
            deleted: false,
        }
    }

    fn gone(id: &str) -> ChangedItem {
        ChangedItem {
            id: id.to_owned(),
            parent_id: None,
            name: None,
            is_folder: false,
            deleted: true,
        }
    }

    fn no_photos(_: &str) -> Vec<Location> {
        Vec::new()
    }

    #[test]
    fn a_child_arriving_before_its_new_folder_is_placed_once_the_batch_is_merged() {
        // Reverse order: the photo, then the album folder, then the folder inside it.
        let items = [
            item("p1", "sub", "x.jpg", false),
            item("sub", "album", "Sub", true),
            item("album", "root", "Album", true),
        ];

        let plan = plan_changes(&root(), "root", &[], &items, &no_photos);

        assert!(!plan.incomplete);
        // The new album is walked completely, which covers the subfolder and the photo in it.
        assert_eq!(plan.walk, [(at("Album"), "album".to_owned())]);
        assert!(plan.relist.is_empty());
        assert_eq!(
            plan.folders
                .iter()
                .map(|f| f.id.as_str())
                .collect::<Vec<_>>(),
            ["album", "sub"]
        );
    }

    #[test]
    fn the_result_does_not_depend_on_the_order_of_the_items() {
        let items = [
            item("album", "root", "Album", true),
            item("sub", "album", "Sub", true),
            item("p1", "sub", "x.jpg", false),
            gone("old"),
        ];
        let known = [folder("old", "root", "Old")];
        let forward = plan_changes(&root(), "root", &known, &items, &no_photos);
        let mut reversed_items = items.to_vec();
        reversed_items.reverse();
        let reversed = plan_changes(&root(), "root", &known, &reversed_items, &no_photos);

        assert_eq!(forward, reversed);
        assert_eq!(forward.remove, [at("Old")]);
    }

    #[test]
    fn a_present_item_beats_a_deletion_of_the_same_id_in_either_order() {
        let known = [folder("a", "root", "Album")];
        for items in [
            vec![gone("a"), item("a", "root", "Album", true)],
            vec![item("a", "root", "Album", true), gone("a")],
        ] {
            let plan = plan_changes(&root(), "root", &known, &items, &no_photos);
            assert!(plan.remove.is_empty(), "{items:?}");
            assert_eq!(plan.relist, [(at("Album"), "a".to_owned())]);
        }
    }

    #[test]
    fn a_deleted_folder_is_removed_and_its_subfolders_leave_the_map() {
        let known = [folder("a", "root", "Album"), folder("b", "a", "Sub")];

        let plan = plan_changes(&root(), "root", &known, &[gone("a")], &no_photos);

        assert_eq!(plan.remove, [at("Album")]);
        assert!(plan.folders.is_empty());
    }

    #[test]
    fn a_renamed_folder_is_a_removal_of_the_old_place_and_a_walk_of_the_new() {
        let known = [folder("a", "root", "Album")];

        let plan = plan_changes(
            &root(),
            "root",
            &known,
            &[item("a", "root", "Holiday", true)],
            &no_photos,
        );

        assert_eq!(plan.remove, [at("Album")]);
        assert_eq!(plan.walk, [(at("Holiday"), "a".to_owned())]);
    }

    #[test]
    fn a_deleted_folder_replaced_by_a_new_one_of_the_same_name_is_removed_then_walked() {
        let known = [folder("old", "root", "Album")];
        let items = [item("new", "root", "Album", true), gone("old")];

        let plan = plan_changes(&root(), "root", &known, &items, &no_photos);

        assert_eq!(plan.remove, [at("Album")]);
        assert_eq!(plan.walk, [(at("Album"), "new".to_owned())]);
    }

    #[test]
    fn a_deleted_photo_relists_the_folder_its_indexed_photo_was_in() {
        let known = [folder("a", "root", "Album")];
        let lookup = |id: &str| {
            if id == "gone-photo" {
                vec![at("Album/x.jpg")]
            } else {
                Vec::new()
            }
        };

        let plan = plan_changes(&root(), "root", &known, &[gone("gone-photo")], &lookup);

        assert!(plan.remove.is_empty());
        assert_eq!(plan.relist, [(at("Album"), "a".to_owned())]);
    }

    #[test]
    fn a_moved_photo_relists_both_the_new_and_the_old_folder() {
        let known = [folder("a", "root", "A"), folder("b", "root", "B")];
        let lookup = |id: &str| {
            if id == "p" {
                vec![at("A/x.jpg")]
            } else {
                Vec::new()
            }
        };

        let plan = plan_changes(
            &root(),
            "root",
            &known,
            &[item("p", "b", "x.jpg", false)],
            &lookup,
        );

        assert_eq!(
            plan.relist,
            [(at("A"), "a".to_owned()), (at("B"), "b".to_owned())]
        );
    }

    #[test]
    fn a_changed_sidecar_relists_its_folder() {
        let known = [folder("a", "root", "Album")];

        let plan = plan_changes(
            &root(),
            "root",
            &known,
            &[item("s", "a", "x.jpg.xmp", false)],
            &no_photos,
        );

        assert_eq!(plan.relist, [(at("Album"), "a".to_owned())]);
    }

    #[test]
    fn an_item_in_an_unknown_folder_makes_the_plan_incomplete() {
        let plan = plan_changes(
            &root(),
            "root",
            &[],
            &[item("p", "mystery", "x.jpg", false)],
            &no_photos,
        );

        assert!(plan.incomplete);
    }

    #[test]
    fn a_folder_cycle_is_unreachable_instead_of_looping() {
        let known = [folder("a", "b", "A"), folder("b", "a", "B")];

        let plan = plan_changes(&root(), "root", &known, &[], &no_photos);

        assert!(plan.folders.is_empty());
    }
}
