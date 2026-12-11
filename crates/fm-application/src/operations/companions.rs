//! Companion files: files that follow a primary file through delete, move, rename and copy
//! (task 0432).
//!
//! A photo's `.xmp` sidecar is the first case. The rules are data ([`RULES`]): a RAW+JPEG pair or
//! an iOS `.aae` sidecar is one more row, not a new branch anywhere. Companions are found at
//! planning time from the parent folder's listing, so the same code serves every provider.
//!
//! Which companions follow depends on what the operation does to the primary
//! ([`Transfer`]), because a sidecar named after the *stem* (`photo.xmp`) can be shared by
//! several primaries (`photo.jpg` and `photo.cr2`):
//!
//! | Operation | `photo.jpg.xmp` | `photo.xmp` |
//! | --- | --- | --- |
//! | delete, trash, move ([`Transfer::Leaves`]) | always | when every photo with that stem is in the batch (the last one leaves) |
//! | rename ([`Transfer::Renames`]) | always | only when no other photo has that stem |
//! | copy ([`Transfer::Copies`]) | always | always (copying leaves the original in place) |

use std::collections::{BTreeMap, HashSet};

use fm_domain::{EntryKind, EntrySummary, Location};
use fm_vfs::{ListOptions, ProviderCapabilities, ProviderRegistry};
use tokio_util::sync::CancellationToken;

use crate::photos::scan::is_photo_name;

/// Entries per listing page.
const LIST_PAGE_SIZE: usize = 1000;

/// How a companion's name derives from its primary's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Naming {
    /// `photo.jpg` -> `photo.jpg.xmp`: the companion extension is appended to the whole name.
    AppendsExtension,
    /// `photo.jpg` -> `photo.xmp`: the companion replaces the primary's extension. It is shared
    /// by every primary with the same stem.
    ReplacesExtension,
}

/// One row of the companion table.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CompanionRule {
    /// Stable id (appears in previews and logs).
    pub id: &'static str,
    /// Whether a file name is a primary of this rule.
    pub is_primary: fn(&str) -> bool,
    /// How the companion is named after its primary.
    pub naming: Naming,
    /// The companion's extension, lower case, without the dot.
    pub extension: &'static str,
    /// Whether a companion that lost its primary is reported as orphaned (task 0432). Only
    /// sidecars that are meaningless without their photo are; a `.jpg` next to a RAW is a photo
    /// in its own right.
    pub orphanable: bool,
}

/// The companion table. Extend it with a row to make another kind of file follow its primary.
pub(crate) const RULES: &[CompanionRule] = &[
    CompanionRule {
        id: "xmp-appended",
        is_primary: is_photo_name,
        naming: Naming::AppendsExtension,
        extension: "xmp",
        orphanable: true,
    },
    CompanionRule {
        id: "xmp-stem",
        is_primary: is_photo_name,
        naming: Naming::ReplacesExtension,
        extension: "xmp",
        orphanable: true,
    },
];

/// What an operation does to its primaries; decides whether a shared companion follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Transfer {
    /// The primary leaves its folder (delete, trash, move).
    Leaves,
    /// The primary gets another name in the same folder.
    Renames,
    /// The primary stays and a copy is made.
    Copies,
}

/// A companion found for one primary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Companion {
    /// The primary it belongs to.
    pub primary: Location,
    /// The companion file.
    pub location: Location,
    /// The rule that matched.
    pub rule: &'static str,
    /// How its name derives from the primary's.
    pub naming: Naming,
}

/// Companions of a batch of sources, with how many sources had a rule that applies.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ResolvedCompanions {
    /// Sources that are the primary of at least one rule (photos, for the preview text).
    pub primary_count: usize,
    /// The companions to add, each once.
    pub companions: Vec<Companion>,
}

/// Why companions could not be resolved.
#[derive(Debug, thiserror::Error)]
pub(crate) enum CompanionError {
    /// A parent folder could not be listed.
    #[error("could not list {folder}: {message}")]
    Listing {
        /// The folder.
        folder: String,
        /// The provider's message.
        message: String,
    },
}

fn extension_of(name: &str) -> Option<&str> {
    let (stem, extension) = name.rsplit_once('.')?;
    (!stem.is_empty()).then_some(extension)
}

fn stem_of(name: &str) -> &str {
    extension_of(name).map_or(name, |extension| &name[..name.len() - extension.len() - 1])
}

/// Which rules have `name` as a primary.
fn rules_for(name: &str) -> impl Iterator<Item = &'static CompanionRule> + '_ {
    RULES.iter().filter(move |rule| (rule.is_primary)(name))
}

/// Whether `name` is the primary of any rule, so its operation needs a companion lookup.
#[must_use]
pub(crate) fn has_rules(name: &str) -> bool {
    rules_for(name).next().is_some()
}

/// The companion name a rule gives to `primary_name`.
pub(crate) fn companion_name(rule: &CompanionRule, primary_name: &str, extension: &str) -> String {
    match rule.naming {
        Naming::AppendsExtension => format!("{primary_name}.{extension}"),
        Naming::ReplacesExtension => format!("{}.{extension}", stem_of(primary_name)),
    }
}

/// The name a companion takes when its primary is renamed from `old` to `new`, or `None` when it
/// keeps its name (the stem did not change).
pub(crate) fn renamed_companion_name(
    naming: Naming,
    companion: &str,
    new_primary: &str,
) -> Option<String> {
    let extension = extension_of(companion)?;
    let name = match naming {
        Naming::AppendsExtension => format!("{new_primary}.{extension}"),
        Naming::ReplacesExtension => format!("{}.{extension}", stem_of(new_primary)),
    };
    (!name.eq_ignore_ascii_case(companion)).then_some(name)
}

/// The companions of the sources named in `batch`, which all live in the folder `entries` lists.
/// Pure: the listing decides, so it is testable without a provider.
#[must_use]
pub(crate) fn find_in_folder(
    transfer: Transfer,
    entries: &[EntrySummary],
    batch: &[&str],
) -> ResolvedCompanions {
    let files: Vec<&EntrySummary> = entries
        .iter()
        .filter(|entry| entry.kind == EntryKind::File)
        .collect();
    let by_name: BTreeMap<String, &EntrySummary> = files
        .iter()
        .map(|entry| (entry.name.to_ascii_lowercase(), *entry))
        .collect();
    let in_batch: HashSet<String> = batch.iter().map(|name| name.to_ascii_lowercase()).collect();
    let mut taken: HashSet<String> = in_batch.clone();
    let mut resolved = ResolvedCompanions::default();
    for source in batch {
        let Some(primary) = by_name.get(&source.to_ascii_lowercase()) else {
            continue;
        };
        let mut matched = false;
        for rule in rules_for(&primary.name) {
            matched = true;
            let name = companion_name(rule, &primary.name, rule.extension).to_ascii_lowercase();
            let Some(companion) = by_name.get(&name) else {
                continue;
            };
            if taken.contains(&name) {
                continue;
            }
            if rule.naming == Naming::ReplacesExtension
                && !shared_companion_follows(transfer, rule, primary, &files, &in_batch)
            {
                continue;
            }
            taken.insert(name);
            resolved.companions.push(Companion {
                primary: primary.location.clone(),
                location: companion.location.clone(),
                rule: rule.id,
                naming: rule.naming,
            });
        }
        if matched {
            resolved.primary_count += 1;
        }
    }
    resolved
}

/// Whether a stem-named companion follows `primary`, given the other primaries with that stem.
fn shared_companion_follows(
    transfer: Transfer,
    rule: &CompanionRule,
    primary: &EntrySummary,
    files: &[&EntrySummary],
    in_batch: &HashSet<String>,
) -> bool {
    let stem = stem_of(&primary.name).to_ascii_lowercase();
    let mut others = files.iter().filter(|other| {
        !other.name.eq_ignore_ascii_case(&primary.name)
            && (rule.is_primary)(&other.name)
            && stem_of(&other.name).eq_ignore_ascii_case(&stem)
    });
    match transfer {
        Transfer::Copies => true,
        Transfer::Renames => others.next().is_none(),
        Transfer::Leaves => others.all(|other| in_batch.contains(&other.name.to_ascii_lowercase())),
    }
}

/// Lists every entry of a folder (all pages).
pub(crate) async fn list_entries(
    providers: &ProviderRegistry,
    folder: &Location,
    cancellation: &CancellationToken,
) -> Result<Option<Vec<EntrySummary>>, String> {
    let provider = providers
        .resolve(folder)
        .map_err(|error| error.to_string())?;
    let capabilities = provider
        .capabilities_for(folder)
        .map_err(|error| error.to_string())?;
    if !capabilities.contains(ProviderCapabilities::LIST) {
        return Err("the location cannot be listed".to_owned());
    }
    let mut entries = Vec::new();
    let mut continuation_token = None;
    loop {
        if cancellation.is_cancelled() {
            return Ok(None);
        }
        let page = provider
            .list(
                folder,
                ListOptions {
                    page_size: LIST_PAGE_SIZE,
                    continuation_token: continuation_token.take(),
                },
                cancellation.clone(),
            )
            .await
            .map_err(|error| error.to_string())?;
        entries.extend(page.entries);
        continuation_token = page.continuation_token;
        if continuation_token.is_none() {
            return Ok(Some(entries));
        }
    }
}

/// Resolves the companions of `sources` through their parent listings. A parent is only listed
/// when one of its sources is the primary of some rule, so ordinary files cost nothing.
///
/// # Errors
///
/// [`CompanionError::Listing`] when a needed parent cannot be listed.
pub(crate) async fn resolve(
    providers: &ProviderRegistry,
    transfer: Transfer,
    sources: &[Location],
    cancellation: &CancellationToken,
) -> Result<ResolvedCompanions, CompanionError> {
    let mut by_parent: BTreeMap<String, (Location, Vec<String>)> = BTreeMap::new();
    for source in sources {
        let Ok(name) = source.name() else { continue };
        if !has_rules(&name) {
            continue;
        }
        let Ok(Some(parent)) = source.parent() else {
            continue;
        };
        by_parent
            .entry(parent.uri.clone())
            .or_insert_with(|| (parent, Vec::new()))
            .1
            .push(name);
    }
    let mut resolved = ResolvedCompanions::default();
    for (parent, names) in by_parent.into_values() {
        let listing = list_entries(providers, &parent, cancellation)
            .await
            .map_err(|message| CompanionError::Listing {
                folder: parent.uri.clone(),
                message,
            })?
            .unwrap_or_default();
        let batch: Vec<&str> = names.iter().map(String::as_str).collect();
        let found = find_in_folder(transfer, &listing, &batch);
        resolved.primary_count += found.primary_count;
        resolved.companions.extend(found.companions);
    }
    Ok(resolved)
}

/// Sidecars in a listing whose photo is gone (task 0432).
///
/// A sidecar named after a photo file (`holiday.jpg.xmp`) is orphaned when that photo is not
/// listed. A sidecar named after the stem (`holiday.xmp`) is only reported when `remembered`
/// says it belonged to a photo (the index saw them together), because a lone `.xmp` can also be
/// a preset or the sidecar of a video. A sidecar whose photo is listed is never an orphan, so a
/// photo that reappears clears its sidecar from the next listing's result.
#[must_use]
pub(crate) fn orphaned_in_folder(
    entries: &[EntrySummary],
    remembered: &HashSet<String>,
) -> Vec<Location> {
    let files: Vec<&EntrySummary> = entries
        .iter()
        .filter(|entry| entry.kind == EntryKind::File)
        .collect();
    let names: HashSet<String> = files
        .iter()
        .map(|entry| entry.name.to_ascii_lowercase())
        .collect();
    let mut orphans: Vec<Location> = Vec::new();
    for sidecar in &files {
        let Some(extension) = extension_of(&sidecar.name) else {
            continue;
        };
        let lowercase = extension.to_ascii_lowercase();
        for rule in RULES
            .iter()
            .filter(|rule| rule.orphanable && rule.extension == lowercase)
        {
            let base = &sidecar.name[..sidecar.name.len() - extension.len() - 1];
            let has_primary = match rule.naming {
                Naming::AppendsExtension => names.contains(&base.to_ascii_lowercase()),
                Naming::ReplacesExtension => files.iter().any(|other| {
                    (rule.is_primary)(&other.name)
                        && stem_of(&other.name).eq_ignore_ascii_case(base)
                }),
            };
            if has_primary {
                // Claimed by some rule: not an orphan whatever the other rules say.
                orphans.retain(|orphan| orphan != &sidecar.location);
                break;
            }
            let named_after_primary =
                rule.naming == Naming::AppendsExtension && (rule.is_primary)(base);
            let remembered_pair = rule.naming == Naming::ReplacesExtension
                && remembered.contains(&sidecar.location.uri);
            if (named_after_primary || remembered_pair) && !orphans.contains(&sidecar.location) {
                orphans.push(sidecar.location.clone());
            }
        }
    }
    orphans.sort_by(|a, b| a.uri.cmp(&b.uri));
    orphans
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::photos::test_support::{listed_file, local};

    fn folder() -> (tempfile::TempDir, Location) {
        let dir = tempfile::tempdir().expect("temp dir");
        let folder = local(&dir.path().join("album"));
        (dir, folder)
    }

    fn entries(folder: &Location, names: &[&str]) -> Vec<EntrySummary> {
        names
            .iter()
            .map(|name| listed_file(folder, name, 10, 1))
            .collect()
    }

    fn names_of(found: &ResolvedCompanions) -> Vec<String> {
        found
            .companions
            .iter()
            .map(|companion| companion.location.name().expect("name"))
            .collect()
    }

    #[test]
    fn photo_jpg_xmp_follows_its_photo() {
        let (_dir, folder) = folder();
        let listing = entries(&folder, &["a.jpg", "a.jpg.xmp", "b.jpg"]);

        let found = find_in_folder(Transfer::Leaves, &listing, &["a.jpg"]);

        assert_eq!(names_of(&found), ["a.jpg.xmp"]);
        assert_eq!(found.primary_count, 1);
        assert_eq!(found.companions[0].rule, "xmp-appended");
    }

    #[test]
    fn photo_xmp_follows_its_photo_and_both_sidecars_follow_together() {
        let (_dir, folder) = folder();
        let only_stem = entries(&folder, &["a.jpg", "a.xmp"]);
        let both = entries(&folder, &["a.jpg", "a.jpg.xmp", "a.xmp"]);

        assert_eq!(
            names_of(&find_in_folder(Transfer::Leaves, &only_stem, &["a.jpg"])),
            ["a.xmp"]
        );
        assert_eq!(
            names_of(&find_in_folder(Transfer::Leaves, &both, &["a.jpg"])),
            ["a.jpg.xmp", "a.xmp"]
        );
    }

    #[test]
    fn a_photo_without_sidecars_and_a_plain_file_have_no_companions() {
        let (_dir, folder) = folder();
        let listing = entries(&folder, &["a.jpg", "notes.txt", "notes.xmp"]);

        let found = find_in_folder(Transfer::Leaves, &listing, &["a.jpg", "notes.txt"]);

        assert!(found.companions.is_empty());
        assert_eq!(found.primary_count, 1);
    }

    #[test]
    fn matching_ignores_case_and_the_listing_order() {
        let (_dir, folder) = folder();
        let sidecar_first = entries(&folder, &["IMG_1.JPG.XMP", "img_1.xmp", "IMG_1.JPG"]);
        let sidecar_last = entries(&folder, &["IMG_1.JPG", "img_1.xmp", "IMG_1.JPG.XMP"]);

        for listing in [&sidecar_first, &sidecar_last] {
            let found = find_in_folder(Transfer::Copies, listing, &["IMG_1.JPG"]);
            let mut names = names_of(&found);
            names.sort();
            assert_eq!(names, ["IMG_1.JPG.XMP", "img_1.xmp"]);
        }
    }

    #[test]
    fn a_stem_sidecar_shared_by_two_photos_leaves_with_the_last_photo_only() {
        let (_dir, folder) = folder();
        let listing = entries(&folder, &["shot.jpg", "shot.cr2", "shot.xmp"]);

        let one = find_in_folder(Transfer::Leaves, &listing, &["shot.jpg"]);
        let both = find_in_folder(Transfer::Leaves, &listing, &["shot.jpg", "shot.cr2"]);

        assert!(one.companions.is_empty(), "the other photo still needs it");
        assert_eq!(names_of(&both), ["shot.xmp"], "taken once, not per photo");
    }

    #[test]
    fn a_shared_stem_sidecar_is_copied_with_either_photo_but_not_renamed_with_one_of_two() {
        let (_dir, folder) = folder();
        let listing = entries(
            &folder,
            &["shot.jpg", "shot.cr2", "shot.xmp", "shot.jpg.xmp"],
        );

        let copied = find_in_folder(Transfer::Copies, &listing, &["shot.jpg"]);
        let renamed = find_in_folder(Transfer::Renames, &listing, &["shot.jpg"]);

        assert_eq!(names_of(&copied), ["shot.jpg.xmp", "shot.xmp"]);
        assert_eq!(names_of(&renamed), ["shot.jpg.xmp"], "only its own sidecar");
    }

    #[test]
    fn a_companion_that_is_itself_a_source_is_not_added_twice() {
        let (_dir, folder) = folder();
        let listing = entries(&folder, &["a.jpg", "a.jpg.xmp"]);

        let found = find_in_folder(Transfer::Leaves, &listing, &["a.jpg.xmp", "a.jpg"]);

        assert!(found.companions.is_empty());
    }

    #[test]
    fn a_directory_named_like_a_photo_has_no_companions() {
        let (_dir, folder) = folder();
        let mut listing = entries(&folder, &["a.jpg.xmp"]);
        let mut directory = listed_file(&folder, "a.jpg", 0, 1);
        directory.kind = EntryKind::Directory;
        listing.push(directory);

        let found = find_in_folder(Transfer::Leaves, &listing, &["a.jpg"]);

        assert!(found.companions.is_empty());
    }

    #[test]
    fn renamed_companions_take_the_new_stem_or_name() {
        assert_eq!(
            renamed_companion_name(Naming::AppendsExtension, "a.jpg.xmp", "b.jpg").as_deref(),
            Some("b.jpg.xmp")
        );
        assert_eq!(
            renamed_companion_name(Naming::ReplacesExtension, "a.xmp", "b.jpg").as_deref(),
            Some("b.xmp")
        );
        assert_eq!(
            renamed_companion_name(Naming::ReplacesExtension, "a.xmp", "a.png"),
            None,
            "a changed extension keeps the stem sidecar where it is"
        );
        assert_eq!(
            renamed_companion_name(Naming::AppendsExtension, "A.JPG.XMP", "a.jpg"),
            None,
            "a case-only difference is no rename"
        );
    }

    #[test]
    fn orphans_are_sidecars_whose_photo_is_not_listed() {
        let (_dir, folder) = folder();
        let listing = entries(
            &folder,
            &[
                "gone.jpg.xmp",
                "kept.jpg",
                "kept.jpg.xmp",
                "preset.xmp",
                "clip.mp4.xmp",
            ],
        );

        let orphans = orphaned_in_folder(&listing, &HashSet::new());

        let names: Vec<String> = orphans.iter().map(|l| l.name().expect("name")).collect();
        assert_eq!(
            names,
            ["gone.jpg.xmp"],
            "preset and video sidecars are not guessed"
        );
    }

    #[test]
    fn a_stem_sidecar_is_an_orphan_only_when_it_belonged_to_a_photo() {
        let (_dir, folder) = folder();
        let listing = entries(&folder, &["gone.xmp", "preset.xmp"]);
        let remembered: HashSet<String> = [listing[0].location.uri.clone()].into();

        let orphans = orphaned_in_folder(&listing, &remembered);

        assert_eq!(orphans.len(), 1);
        assert_eq!(orphans[0].name().expect("name"), "gone.xmp");
    }

    #[test]
    fn a_photo_that_reappears_makes_its_sidecar_a_non_orphan_again() {
        let (_dir, folder) = folder();
        let without = entries(&folder, &["a.jpg.xmp", "b.xmp"]);
        let with = entries(&folder, &["a.jpg.xmp", "b.xmp", "a.jpg", "b.png"]);
        let remembered: HashSet<String> = [without[1].location.uri.clone()].into();

        assert_eq!(orphaned_in_folder(&without, &remembered).len(), 2);
        assert!(orphaned_in_folder(&with, &remembered).is_empty());
    }

    #[tokio::test]
    async fn companions_resolve_through_the_vfs_on_the_fake_graph_whatever_the_listing_order() {
        use crate::photos::test_support::{onedrive, registry};
        use fm_vfs_onedrive::fixture::GraphFixture;

        let fixture = GraphFixture::start().await;
        for name in ["beach.jpg.xmp", "beach.jpg", "beach.xmp", "other.jpg"] {
            fixture.create_file("", name, b"x").await;
        }
        fixture
            .set_children_order(
                "",
                vec!["beach.jpg.xmp", "beach.xmp", "other.jpg", "beach.jpg"],
            )
            .await;
        let providers = registry(Some(&fixture));
        let sources = [onedrive("beach.jpg"), onedrive("other.jpg")];

        let found = resolve(
            &providers,
            Transfer::Leaves,
            &sources,
            &CancellationToken::new(),
        )
        .await
        .expect("resolved");

        let mut names = names_of(&found);
        names.sort();
        assert_eq!(names, ["beach.jpg.xmp", "beach.xmp"]);
        assert_eq!(found.primary_count, 2);
    }
}
