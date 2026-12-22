//! Saved disk-usage scans and their comparison (task 0516): "what grew since last month".
//!
//! A scan is kept as the bounded tree the response already holds, gzip-compressed, one file per
//! scan under `<settings>/disk-usage-scans`. The first line is the summary, so listing does not
//! decompress the trees. Folder snapshots (0268) record every file for verification and are not
//! reused here: a disk-usage tree is depth-capped and aggregated.
//!
//! Owns no locks.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};

use chrono::Utc;
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use fm_transport_dto::{
    CompareDiskUsageScanResponseDto, DiskUsageChangeDto, DiskUsageNodeDto, DiskUsageNodeKindDto,
    DiskUsageTreeDto, LocationDto, SavedDiskUsageScanDto, ScanDiskUsageResponseDto,
};
use uuid::Uuid;

use crate::ApplicationError;

const DIRECTORY: &str = "disk-usage-scans";
const EXTENSION: &str = "json.gz";
/// Largest changes returned; the rest are too small to matter.
const MAX_CHANGES: usize = 2_000;
/// Refuses to inflate a saved tree beyond this, whatever the file on disk says.
const MAX_DECOMPRESSED_BYTES: u64 = 256 * 1024 * 1024;
/// Prefix of the synthetic node that sums the small files of an over-wide folder.
const AGGREGATE_PREFIX: &str = "Small files (";

/// The saved scans on this host.
#[derive(Debug, Clone)]
pub(crate) struct SavedScans {
    directory: PathBuf,
}

impl SavedScans {
    pub(crate) fn new(settings_directory: &Path) -> Self {
        Self {
            directory: settings_directory.join(DIRECTORY),
        }
    }

    /// Writes `result` as a new saved scan.
    pub(crate) fn save(
        &self,
        result: &ScanDiskUsageResponseDto,
    ) -> Result<SavedDiskUsageScanDto, ApplicationError> {
        let summary = SavedDiskUsageScanDto {
            id: Uuid::new_v4(),
            created_at: Utc::now(),
            location: result.root.location.clone(),
            logical_bytes: result.root.logical_bytes,
            physical_bytes: result.root.physical_bytes,
        };
        fs::create_dir_all(&self.directory).map_err(storage)?;
        // Written whole under another name, so a crash never leaves half a scan listed.
        let partial = self.directory.join(format!(".{}.partial", summary.id));
        let mut encoder = GzEncoder::new(
            fs::File::create(&partial).map_err(storage)?,
            Compression::default(),
        );
        write_json_line(&mut encoder, &summary)?;
        write_json_line(&mut encoder, &DiskUsageTreeDto::from_root(&result.root))?;
        encoder.finish().map_err(storage)?;
        fs::rename(&partial, self.path(summary.id)).map_err(storage)?;
        Ok(summary)
    }

    /// The scans of `location`, newest first. Unreadable files are skipped.
    pub(crate) fn list(
        &self,
        location: &LocationDto,
    ) -> Result<Vec<SavedDiskUsageScanDto>, ApplicationError> {
        let entries = match fs::read_dir(&self.directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(storage(error)),
        };
        let mut scans = entries
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(EXTENSION))
            .filter_map(|entry| read_summary(&entry.path()).ok())
            .filter(|summary| same_folder(&summary.location, location))
            .collect::<Vec<_>>();
        scans.sort_by_key(|scan| std::cmp::Reverse(scan.created_at));
        Ok(scans)
    }

    /// Removes a saved scan; removing one that is gone succeeds.
    pub(crate) fn delete(&self, id: Uuid) -> Result<(), ApplicationError> {
        match fs::remove_file(self.path(id)) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(storage(error)),
        }
    }

    /// Compares `current` with the saved scan `id` of the same folder.
    pub(crate) fn compare(
        &self,
        id: Uuid,
        current: &ScanDiskUsageResponseDto,
    ) -> Result<CompareDiskUsageScanResponseDto, ApplicationError> {
        let file = fs::File::open(self.path(id)).map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => ApplicationError::NotFound,
            _ => storage(error),
        })?;
        let mut lines = BufReader::new(GzDecoder::new(file).take(MAX_DECOMPRESSED_BYTES)).lines();
        let mut next_line = || lines.next().ok_or_else(corrupt)?.map_err(|_| corrupt());
        let saved: SavedDiskUsageScanDto =
            serde_json::from_str(&next_line()?).map_err(|_| corrupt())?;
        if !same_folder(&saved.location, &current.root.location) {
            return Err(ApplicationError::InvalidRequest(
                "the saved scan is of another folder".to_owned(),
            ));
        }
        let tree: DiskUsageTreeDto = serde_json::from_str(&next_line()?).map_err(|_| corrupt())?;
        let previous = tree.to_root().ok_or_else(corrupt)?;
        Ok(CompareDiskUsageScanResponseDto {
            saved,
            changes: changes(&previous, &current.root),
        })
    }

    fn path(&self, id: Uuid) -> PathBuf {
        self.directory.join(format!("{id}.{EXTENSION}"))
    }
}

fn storage(error: std::io::Error) -> ApplicationError {
    ApplicationError::PlatformOperationFailed(error.to_string())
}

fn corrupt() -> ApplicationError {
    ApplicationError::InvalidRequest("the saved scan cannot be read".to_owned())
}

fn write_json_line(
    writer: &mut impl Write,
    value: &impl serde::Serialize,
) -> Result<(), ApplicationError> {
    serde_json::to_writer(&mut *writer, value).map_err(|_| ApplicationError::Internal)?;
    writer.write_all(b"\n").map_err(storage)
}

fn read_summary(path: &Path) -> Result<SavedDiskUsageScanDto, ApplicationError> {
    let file = fs::File::open(path).map_err(storage)?;
    let mut line = String::new();
    BufReader::new(GzDecoder::new(file).take(64 * 1024))
        .read_line(&mut line)
        .map_err(storage)?;
    serde_json::from_str(&line).map_err(|_| corrupt())
}

/// Whether two locations name one folder, a trailing slash aside.
fn same_folder(left: &LocationDto, right: &LocationDto) -> bool {
    left.provider_id == right.provider_id
        && left.uri.trim_end_matches('/') == right.uri.trim_end_matches('/')
}

fn changes(previous: &DiskUsageNodeDto, current: &DiskUsageNodeDto) -> Vec<DiskUsageChangeDto> {
    let mut found = Vec::new();
    let mut pending = vec![(Some(previous), Some(current))];
    while let Some((before, after)) = pending.pop() {
        let Some(node) = after.or(before) else {
            continue;
        };
        let previous_bytes = before.map_or(0, |node| node.physical_bytes);
        let current_bytes = after.map_or(0, |node| node.physical_bytes);
        if previous_bytes != current_bytes {
            found.push(DiskUsageChangeDto {
                location: node.location.clone(),
                name: node.name.clone(),
                kind: node.kind,
                previous_bytes,
                current_bytes,
            });
        }
        // A folder one scan did not open says nothing about its children.
        let (Some(before), Some(after)) = (before, after) else {
            continue;
        };
        if before.kind != DiskUsageNodeKindDto::Directory || before.collapsed || after.collapsed {
            continue;
        }
        let mut children: BTreeMap<&str, (Option<_>, Option<_>)> = BTreeMap::new();
        for child in named_children(before) {
            children.entry(&child.name).or_default().0 = Some(child);
        }
        for child in named_children(after) {
            children.entry(&child.name).or_default().1 = Some(child);
        }
        pending.extend(children.into_values());
    }
    found.sort_by(|left, right| {
        right
            .current_bytes
            .abs_diff(right.previous_bytes)
            .cmp(&left.current_bytes.abs_diff(left.previous_bytes))
            .then_with(|| left.location.uri.cmp(&right.location.uri))
    });
    found.truncate(MAX_CHANGES);
    found
}

/// Children that are real entries: the small-files sum shares its folder's location.
fn named_children(node: &DiskUsageNodeDto) -> impl Iterator<Item = &DiskUsageNodeDto> {
    node.children.iter().filter(|child| {
        !(child.kind == DiskUsageNodeKindDto::File && child.name.starts_with(AGGREGATE_PREFIX))
            || child.location != node.location
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(uri: &str, bytes: u64, children: Vec<DiskUsageNodeDto>) -> DiskUsageNodeDto {
        DiskUsageNodeDto {
            name: uri.rsplit('/').next().unwrap_or_default().to_owned(),
            location: LocationDto {
                provider_id: "local".to_owned(),
                uri: uri.to_owned(),
            },
            kind: DiskUsageNodeKindDto::Directory,
            logical_bytes: bytes,
            physical_bytes: bytes,
            shared_bytes: 0,
            collapsed: false,
            children,
        }
    }

    fn result(root: DiskUsageNodeDto) -> ScanDiskUsageResponseDto {
        ScanDiskUsageResponseDto {
            root,
            unreadable_entries: 0,
            unreadable: Vec::new(),
            scanned_entries: 0,
            cleanup_candidates: Vec::new(),
            shared_extents_measured: false,
        }
    }

    #[test]
    fn a_saved_scan_is_listed_compared_and_deleted() {
        let settings = tempfile::tempdir().expect("settings");
        let scans = SavedScans::new(settings.path());
        let before = result(node(
            "sftp://host/data",
            110,
            vec![
                node("sftp://host/data/gone", 10, Vec::new()),
                node(
                    "sftp://host/data/grew",
                    100,
                    vec![node("sftp://host/data/grew/a", 100, Vec::new())],
                ),
            ],
        ));
        let saved = scans.save(&before).expect("save");
        assert_eq!(
            scans.list(&before.root.location).expect("list"),
            std::slice::from_ref(&saved)
        );
        let other = node("sftp://host/other", 0, Vec::new()).location;
        assert!(scans.list(&other).expect("list").is_empty());

        let after = result(node(
            "sftp://host/data",
            400,
            vec![
                node(
                    "sftp://host/data/grew",
                    350,
                    vec![node("sftp://host/data/grew/a", 350, Vec::new())],
                ),
                node("sftp://host/data/new", 50, Vec::new()),
            ],
        ));
        let compared = scans.compare(saved.id, &after).expect("compare");
        let summary = compared
            .changes
            .iter()
            .map(|change| {
                (
                    change.name.as_str(),
                    change.previous_bytes,
                    change.current_bytes,
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            summary,
            [
                ("data", 110, 400),
                ("grew", 100, 350),
                ("a", 100, 350),
                ("new", 0, 50),
                ("gone", 10, 0),
            ]
        );

        scans.delete(saved.id).expect("delete");
        scans.delete(saved.id).expect("deleting twice");
        assert_eq!(
            scans.compare(saved.id, &after),
            Err(ApplicationError::NotFound)
        );
    }

    #[test]
    fn a_folder_either_scan_did_not_open_is_compared_as_a_whole() {
        let mut closed = node("file:///d/closed", 5, Vec::new());
        closed.collapsed = true;
        let before = node("file:///d", 5, vec![closed]);
        let after = node(
            "file:///d",
            9,
            vec![node(
                "file:///d/closed",
                9,
                vec![node("file:///d/closed/x", 9, Vec::new())],
            )],
        );
        let names = changes(&before, &after)
            .into_iter()
            .map(|change| change.name)
            .collect::<Vec<_>>();
        assert_eq!(names, ["d", "closed"]);
    }

    #[test]
    fn a_scan_of_another_folder_is_not_compared() {
        let settings = tempfile::tempdir().expect("settings");
        let scans = SavedScans::new(settings.path());
        let saved = scans
            .save(&result(node("file:///a", 1, Vec::new())))
            .expect("save");
        assert!(matches!(
            scans.compare(saved.id, &result(node("file:///b", 1, Vec::new()))),
            Err(ApplicationError::InvalidRequest(_))
        ));
    }
}
