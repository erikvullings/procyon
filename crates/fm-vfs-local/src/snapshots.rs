//! Earlier copies of a file that the storage layer already keeps in snapshot directories (task
//! 0534): ZFS `.zfs/snapshot/<name>`, snapper `.snapshots/<n>/snapshot` and plain Btrfs
//! `.snapshots/<name>` layouts.
//!
//! This only reads the file system: it walks up from the file looking for a snapshot directory,
//! and for each snapshot checks that the same relative path exists inside it. The sources the
//! operating system keeps (Time Machine, local snapshots, shadow copies, File History) are in
//! [`crate::backups`].

use chrono::{DateTime, NaiveDateTime, Utc};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Which snapshot mechanism holds a version.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnapshotKind {
    /// A ZFS snapshot under `<dataset>/.zfs/snapshot`.
    Zfs,
    /// A snapper snapshot (`.snapshots/<n>/snapshot`, with an `info.xml`).
    Snapper,
    /// A Btrfs snapshot subvolume placed directly under `.snapshots`.
    Btrfs,
    /// A macOS Time Machine backup.
    TimeMachine,
    /// A local APFS snapshot that macOS keeps on the volume itself.
    LocalSnapshot,
    /// A Windows volume shadow copy, read through its `@GMT-...` path.
    ShadowCopy,
    /// A copy kept by Windows File History.
    FileHistory,
}

/// One earlier copy of a file or folder.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SnapshotVersion {
    /// The mechanism that keeps it.
    pub kind: SnapshotKind,
    /// The snapshot's name (ZFS), number (snapper) or folder name (Btrfs).
    pub snapshot: String,
    /// When the snapshot was taken (snapper's `info.xml`, else the snapshot folder's mtime).
    pub snapshot_time: Option<DateTime<Utc>>,
    /// Modification time of the file inside the snapshot.
    pub modified: Option<DateTime<Utc>>,
    /// Size of the file in the snapshot (0 for a folder).
    pub size: u64,
    /// Whether the copy is a folder.
    pub is_directory: bool,
    /// Where the copy can be read (read-only).
    pub path: PathBuf,
}

/// Lists the copies of `path` in every snapshot directory above it, newest snapshot first.
///
/// `path` must be absolute. A snapshot that does not contain the path (the file did not exist
/// yet) is skipped, as is one that cannot be read.
pub fn snapshot_versions(path: &Path) -> io::Result<Vec<SnapshotVersion>> {
    versions_on_one_filesystem(path, filesystem_of)
}

/// The device a path is on. Each ZFS dataset and Btrfs subvolume has its own.
#[cfg(unix)]
fn filesystem_of(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    fs::symlink_metadata(path)
        .ok()
        .map(|metadata| metadata.dev())
}

#[cfg(not(unix))]
fn filesystem_of(_path: &Path) -> Option<u64> {
    None
}

fn versions_on_one_filesystem(
    path: &Path,
    filesystem: impl Fn(&Path) -> Option<u64>,
) -> io::Result<Vec<SnapshotVersion>> {
    if !path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "snapshot lookup needs an absolute path",
        ));
    }
    let mut versions = Vec::new();
    // A deleted file has no device of its own; its folder's is the one that held it.
    let own = filesystem(path).or_else(|| path.parent().and_then(&filesystem));
    for root in path.ancestors().skip(1) {
        // The snapshots of a parent dataset only hold the empty mount point of a nested one.
        if own.is_some() && filesystem(root) != own {
            continue;
        }
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let zfs = root.join(".zfs").join("snapshot");
        if zfs.is_dir() {
            collect(&zfs, relative, SnapshotKind::Zfs, &mut versions);
        }
        let snapshots = root.join(".snapshots");
        if snapshots.is_dir() {
            collect(&snapshots, relative, SnapshotKind::Snapper, &mut versions);
        }
    }
    newest_first(&mut versions);
    Ok(versions)
}

/// Orders copies by when their snapshot was taken, newest first.
pub(crate) fn newest_first(versions: &mut [SnapshotVersion]) {
    versions.sort_by(|left, right| {
        right
            .snapshot_time
            .cmp(&left.snapshot_time)
            .then_with(|| right.snapshot.cmp(&left.snapshot))
    });
}

/// The copy of a file or folder at `candidate`, if the snapshot holds one.
pub(crate) fn copy_at(
    kind: SnapshotKind,
    snapshot: String,
    snapshot_time: Option<DateTime<Utc>>,
    candidate: PathBuf,
) -> Option<SnapshotVersion> {
    let metadata = fs::symlink_metadata(&candidate).ok()?;
    Some(SnapshotVersion {
        kind,
        snapshot,
        snapshot_time,
        modified: metadata.modified().ok().map(DateTime::<Utc>::from),
        size: if metadata.is_file() {
            metadata.len()
        } else {
            0
        },
        is_directory: metadata.is_dir(),
        path: candidate,
    })
}

fn collect(directory: &Path, relative: &Path, kind: SnapshotKind, out: &mut Vec<SnapshotVersion>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let snapshot_dir = entry.path();
        if !snapshot_dir.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        // snapper keeps the files under `<n>/snapshot`; plain Btrfs snapshots are the tree itself.
        let (kind, content_root) = if kind == SnapshotKind::Snapper {
            let inner = snapshot_dir.join("snapshot");
            if inner.is_dir() {
                (SnapshotKind::Snapper, inner)
            } else {
                (SnapshotKind::Btrfs, snapshot_dir.clone())
            }
        } else {
            (kind, snapshot_dir.clone())
        };
        out.extend(copy_at(
            kind,
            name,
            snapper_time(&snapshot_dir).or_else(|| modified(&snapshot_dir)),
            content_root.join(relative),
        ));
    }
}

fn modified(path: &Path) -> Option<DateTime<Utc>> {
    fs::metadata(path)
        .ok()?
        .modified()
        .ok()
        .map(DateTime::<Utc>::from)
}

/// The `<date>YYYY-MM-DD HH:MM:SS</date>` of a snapper `info.xml` (UTC).
fn snapper_time(snapshot_dir: &Path) -> Option<DateTime<Utc>> {
    let info = fs::read_to_string(snapshot_dir.join("info.xml")).ok()?;
    let start = info.find("<date>")? + "<date>".len();
    let end = start + info[start..].find("</date>")?;
    NaiveDateTime::parse_from_str(info[start..end].trim(), "%Y-%m-%d %H:%M:%S")
        .ok()
        .map(|naive| naive.and_utc())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, content: &str) {
        fs::create_dir_all(path.parent().expect("parent")).expect("directories");
        fs::write(path, content).expect("file");
    }

    #[test]
    fn zfs_snapshots_that_hold_the_file_are_listed() {
        let dataset = tempfile::tempdir().expect("dataset");
        write(&dataset.path().join("docs/report.txt"), "now");
        write(
            &dataset.path().join(".zfs/snapshot/daily-1/docs/report.txt"),
            "yesterday!",
        );
        write(
            &dataset.path().join(".zfs/snapshot/daily-0/docs/report.txt"),
            "older and longer",
        );
        // This snapshot predates the file.
        fs::create_dir_all(dataset.path().join(".zfs/snapshot/first")).expect("empty snapshot");

        let versions = snapshot_versions(&dataset.path().join("docs/report.txt")).expect("lookup");

        let names: Vec<_> = versions.iter().map(|v| v.snapshot.as_str()).collect();
        assert_eq!(versions.len(), 2, "{names:?}");
        assert!(versions.iter().all(|v| v.kind == SnapshotKind::Zfs));
        assert!(!names.contains(&"first"));
        let older = versions
            .iter()
            .find(|v| v.snapshot == "daily-0")
            .expect("daily-0");
        assert_eq!(older.size, "older and longer".len() as u64);
        assert!(older.path.ends_with("daily-0/docs/report.txt"));
    }

    #[test]
    fn snapper_and_btrfs_layouts_are_told_apart_and_ordered_by_snapshot_time() {
        let volume = tempfile::tempdir().expect("volume");
        write(&volume.path().join("home/notes.md"), "current");
        write(
            &volume.path().join(".snapshots/1/snapshot/home/notes.md"),
            "one",
        );
        write(
            &volume.path().join(".snapshots/1/info.xml"),
            "<snapshot><num>1</num><date>2026-01-02 03:04:05</date></snapshot>",
        );
        write(
            &volume.path().join(".snapshots/2/snapshot/home/notes.md"),
            "two!",
        );
        write(
            &volume.path().join(".snapshots/2/info.xml"),
            "<snapshot><num>2</num><date>2026-03-04 05:06:07</date></snapshot>",
        );
        write(
            &volume.path().join(".snapshots/manual/home/notes.md"),
            "plain",
        );

        let versions = snapshot_versions(&volume.path().join("home/notes.md")).expect("lookup");

        assert_eq!(versions.len(), 3);
        let kind_of = |name: &str| {
            versions
                .iter()
                .find(|v| v.snapshot == name)
                .expect("snapshot listed")
                .kind
        };
        assert_eq!(kind_of("1"), SnapshotKind::Snapper);
        assert_eq!(kind_of("2"), SnapshotKind::Snapper);
        assert_eq!(kind_of("manual"), SnapshotKind::Btrfs);
        let position = |name: &str| versions.iter().position(|v| v.snapshot == name);
        assert!(position("2") < position("1"), "newest snapshot first");
        let two = versions.iter().find(|v| v.snapshot == "2").expect("two");
        assert_eq!(
            two.snapshot_time.map(|time| time.to_rfc3339()),
            Some("2026-03-04T05:06:07+00:00".to_owned())
        );
    }

    #[test]
    fn folders_are_found_too_and_a_relative_path_is_refused() {
        let dataset = tempfile::tempdir().expect("dataset");
        fs::create_dir_all(dataset.path().join("photos")).expect("folder");
        fs::create_dir_all(dataset.path().join(".zfs/snapshot/s1/photos")).expect("snapshot");

        let versions = snapshot_versions(&dataset.path().join("photos")).expect("lookup");
        assert_eq!(versions.len(), 1);
        assert!(versions[0].is_directory);

        assert!(snapshot_versions(Path::new("photos")).is_err());
    }

    #[test]
    fn a_parent_datasets_snapshots_are_not_offered_for_a_nested_one() {
        let pool = tempfile::tempdir().expect("pool");
        write(&pool.path().join("child/a.txt"), "now");
        write(&pool.path().join(".zfs/snapshot/p/child/a.txt"), "not it");
        write(&pool.path().join("child/.zfs/snapshot/c/a.txt"), "then");
        let child = pool.path().join("child");

        let versions = versions_on_one_filesystem(&child.join("a.txt"), |path| {
            Some(u64::from(path.starts_with(&child)))
        })
        .expect("lookup");

        let names: Vec<_> = versions.iter().map(|v| v.snapshot.as_str()).collect();
        assert_eq!(names, ["c"]);
    }
}
