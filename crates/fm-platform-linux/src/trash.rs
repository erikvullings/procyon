//! The freedesktop.org Trash specification 1.0 (task 0496).
//!
//! A file is moved to the trash of the volume it lives on, so trashing never copies data:
//! the home trash (`$XDG_DATA_HOME/Trash`) for the home volume, `$topdir/.Trash/$uid` (only
//! when `.Trash` is a real, sticky directory) or `$topdir/.Trash-$uid` on any other volume.
//! Anyone who can write to a volume can plant those folders, so one is only used (or listed)
//! when it, `files/` and `info/` are real directories of this user that nobody else can write.
//! Every trashed file gets an `info/<name>.trashinfo` recording where it came from, written
//! *before* the move, so a crash leaves a harmless info file rather than an unrestorable file.
//! Files the desktop's own trash UI (Nautilus, Dolphin) shows are the same files, so restore
//! works from either side.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{Read as _, Write as _};
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use chrono::Local;
use fm_platform::PlatformError;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode, percent_encode};

/// A record holds a path and a date; anything larger is not one.
const MAX_RECORD_BYTES: u64 = 64 * 1024;

/// Everything but unreserved characters and `/` is percent-encoded in `Path=`.
const PATH_ENCODE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'/')
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

fn io(message: impl Into<String>) -> PlatformError {
    PlatformError::Io {
        message: message.into(),
    }
}

/// Where trashed items go for one user.
#[derive(Debug, Clone)]
pub struct Trash {
    home_trash: PathBuf,
    uid: u32,
}

/// A file that was moved to the trash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrashedItem {
    /// Where the file now lives (`…/Trash/files/<name>`).
    pub trashed_path: PathBuf,
}

/// One item currently in a trash, as listed by [`Trash::list`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrashEntry {
    /// Where the file lives now (`…/Trash/files/<name>`).
    pub trashed_path: PathBuf,
    /// Where it came from, when its record is intact.
    pub original_path: Option<PathBuf>,
    /// `DeletionDate=` of the record (local time, `YYYY-MM-DDThh:mm:ss`), when intact.
    pub deleted_at: Option<String>,
}

impl Trash {
    /// A trash rooted at `data_home` (the `XDG_DATA_HOME` directory) for user `uid`.
    #[must_use]
    pub fn new(data_home: PathBuf, uid: u32) -> Self {
        Self {
            home_trash: data_home.join("Trash"),
            uid,
        }
    }

    /// The current user's trash, honouring `XDG_DATA_HOME` and defaulting to `~/.local/share`.
    pub fn from_environment() -> Result<Self, PlatformError> {
        let data_home = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .filter(|path| path.is_absolute())
                    .map(|home| home.join(".local/share"))
            })
            .ok_or_else(|| io("no home directory to hold the trash"))?;
        let uid = rustix::process::getuid().as_raw();
        Ok(Self::new(data_home, uid))
    }

    /// Moves `path` (a file, folder or symlink, never followed) to the trash of its volume.
    pub fn trash(&self, path: &Path) -> Result<TrashedItem, PlatformError> {
        if !path.is_absolute() {
            return Err(io("only absolute paths can be trashed"));
        }
        let metadata = fs::symlink_metadata(path).map_err(|_| PlatformError::NotFound {
            path: path.display().to_string(),
        })?;
        let mounts = read_mount_points();
        let (directory, recorded_path) = self.trash_directory_for(path, metadata.dev(), &mounts)?;
        self.trash_into(path, &directory, &recorded_path)
    }

    /// Records `path` in the trash folder `directory` and moves it there.
    fn trash_into(
        &self,
        path: &Path,
        directory: &Path,
        recorded_path: &Path,
    ) -> Result<TrashedItem, PlatformError> {
        let files = directory.join("files");
        let info = directory.join("info");
        for sub in [&files, &info] {
            create_private_directory(sub)?;
            // The home trash is the person's own to arrange; a volume's may have been planted.
            if directory != self.home_trash && !is_private_directory(sub, self.uid) {
                return Err(unsafe_trash(sub));
            }
        }
        let name = path
            .file_name()
            .ok_or_else(|| io("the root cannot be trashed"))?;
        let (unique_name, mut info_file) = claim_name(&info, name)?;
        let trashed_path = files.join(&unique_name);
        let info_path = info_file_path(&info, &unique_name);
        // Raw bytes, so a file name that is not UTF-8 still round-trips.
        let body = format!(
            "[Trash Info]\nPath={}\nDeletionDate={}\n",
            percent_encode(recorded_path.as_os_str().as_bytes(), PATH_ENCODE),
            Local::now().format("%Y-%m-%dT%H:%M:%S"),
        );
        if let Err(error) = info_file.write_all(body.as_bytes()) {
            let _ = fs::remove_file(&info_path);
            return Err(io(format!(
                "the trash record could not be written: {error}"
            )));
        }
        drop(info_file);
        if let Err(error) = fs::rename(path, &trashed_path) {
            let _ = fs::remove_file(&info_path);
            return Err(io(format!(
                "the file could not be moved to the trash: {error}"
            )));
        }
        Ok(TrashedItem { trashed_path })
    }

    /// Moves a trashed file back to `original`, which must not exist, and removes its record.
    pub fn restore(&self, trashed: &Path, original: &Path) -> Result<(), PlatformError> {
        if let Some(parent) = original.parent() {
            // A link on a stick must not lead a restore off that volume.
            if let Some(top) = self.volume_of(trashed) {
                let existing = parent.ancestors().find(|folder| folder.exists());
                let inside = existing
                    .and_then(|folder| folder.canonicalize().ok())
                    .zip(top.canonicalize().ok())
                    .is_some_and(|(folder, top)| folder.starts_with(top));
                if !inside {
                    return Err(io("the original folder now leads off its volume"));
                }
            }
            fs::create_dir_all(parent)
                .map_err(|error| io(format!("the folder is gone: {error}")))?;
        }
        rename_without_replacing(trashed, original)?;
        if let Some(info) = info_path_for(trashed) {
            let _ = fs::remove_file(info);
        }
        Ok(())
    }

    /// The original location recorded for a trashed file, when its record is intact.
    #[must_use]
    pub fn original_path(&self, trashed: &Path) -> Option<PathBuf> {
        let info = read_record(&info_path_for(trashed)?)?;
        let recorded = info
            .lines()
            .find_map(|line| line.strip_prefix("Path="))?
            .trim();
        let path = PathBuf::from(OsString::from_vec(
            percent_decode(recorded.as_bytes()).collect(),
        ));
        if path
            .components()
            .any(|component| component == std::path::Component::ParentDir)
        {
            return None;
        }
        let Some(top) = self.volume_of(trashed) else {
            // The home trash records absolute paths.
            return path.is_absolute().then_some(path);
        };
        // Relative to the volume top directory that holds this trash, and never outside it.
        let path = top.join(path);
        path.starts_with(&top).then_some(path)
    }

    /// The top directory of the volume whose trash holds `trashed`; `None` for the home trash.
    fn volume_of(&self, trashed: &Path) -> Option<PathBuf> {
        let directory = trashed.parent()?.parent()?;
        if directory == self.home_trash {
            return None;
        }
        let top = if directory.parent()?.file_name()? == ".Trash" {
            directory.parent()?.parent()?
        } else {
            directory.parent()?
        };
        Some(top.to_path_buf())
    }

    /// Permanently deletes those of `items` that are in a trash [`Self::list_in`] covers, with
    /// their records, and returns how many went. Anything else is left alone.
    pub fn purge_in(
        &self,
        mount_points: &[PathBuf],
        items: &[PathBuf],
    ) -> Result<usize, PlatformError> {
        let wanted: std::collections::HashSet<&Path> = items.iter().map(PathBuf::as_path).collect();
        let mut removed = 0;
        let mut failure = None;
        for entry in self.list_in(mount_points) {
            let path = entry.trashed_path;
            if !wanted.contains(path.as_path()) {
                continue;
            }
            let result = match fs::symlink_metadata(&path) {
                Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(&path),
                _ => fs::remove_file(&path),
            };
            match result {
                Ok(()) => {
                    removed += 1;
                    if let Some(info) = info_path_for(&path) {
                        let _ = fs::remove_file(info);
                    }
                }
                Err(error) => {
                    failure.get_or_insert_with(|| {
                        io(format!("{} could not be removed: {error}", path.display()))
                    });
                }
            }
        }
        failure.map_or(Ok(removed), Err)
    }

    /// [`Self::purge_in`] for the volumes the system currently has mounted.
    pub fn purge(&self, items: &[PathBuf]) -> Result<usize, PlatformError> {
        self.purge_in(&read_mount_points(), items)
    }

    /// Every item in the home trash and in the trash of each volume in `mount_points`.
    #[must_use]
    pub fn list_in(&self, mount_points: &[PathBuf]) -> Vec<TrashEntry> {
        let mut entries = Vec::new();
        for directory in self.trash_directories(mount_points) {
            let Ok(files) = fs::read_dir(directory.join("files")) else {
                continue;
            };
            for file in files.flatten() {
                let trashed_path = file.path();
                let record = info_path_for(&trashed_path).and_then(|info| read_record(&info));
                entries.push(TrashEntry {
                    original_path: self.original_path(&trashed_path),
                    deleted_at: record.and_then(|text| {
                        text.lines()
                            .find_map(|line| line.strip_prefix("DeletionDate="))
                            .map(|date| date.trim().to_owned())
                    }),
                    trashed_path,
                });
            }
        }
        entries.sort_by(|a, b| a.trashed_path.cmp(&b.trashed_path));
        entries
    }

    /// [`Self::list_in`] for the volumes the system currently has mounted.
    #[must_use]
    pub fn list(&self) -> Vec<TrashEntry> {
        self.list_in(&read_mount_points())
    }

    /// Permanently deletes everything in the trash folders [`Self::list_in`] covers, records
    /// included (also orphaned ones). Returns the number of items removed; items that cannot
    /// be removed stay, and the first failure is returned once the rest are done.
    pub fn empty_in(&self, mount_points: &[PathBuf]) -> Result<usize, PlatformError> {
        let mut removed = 0;
        let mut failure = None;
        for directory in self.trash_directories(mount_points) {
            for (sub, counts) in [("files", true), ("info", false)] {
                let Ok(entries) = fs::read_dir(directory.join(sub)) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    let result = match entry.file_type() {
                        Ok(kind) if kind.is_dir() => fs::remove_dir_all(&path),
                        _ => fs::remove_file(&path),
                    };
                    match result {
                        Ok(()) => removed += usize::from(counts),
                        Err(error) => {
                            failure.get_or_insert_with(|| {
                                io(format!("{} could not be removed: {error}", path.display()))
                            });
                        }
                    }
                }
            }
        }
        failure.map_or(Ok(removed), Err)
    }

    /// [`Self::empty_in`] for the volumes the system currently has mounted.
    pub fn empty(&self) -> Result<usize, PlatformError> {
        self.empty_in(&read_mount_points())
    }

    /// The trash folders that exist: the home trash, then each volume's `.Trash/$uid` (when
    /// usable) and `.Trash-$uid`.
    fn trash_directories(&self, mount_points: &[PathBuf]) -> Vec<PathBuf> {
        let mut directories = vec![self.home_trash.clone()];
        for top in mount_points {
            let shared = top.join(".Trash");
            if is_usable_shared_trash(&shared) {
                directories.push(shared.join(self.uid.to_string()));
            }
            directories.push(top.join(format!(".Trash-{}", self.uid)));
        }
        directories.retain(|directory| {
            if *directory == self.home_trash {
                // The person's own trash may be a link they made.
                return directory.is_dir();
            }
            is_private_directory(directory, self.uid)
                && ["files", "info"].iter().all(|sub| {
                    let path = directory.join(sub);
                    fs::symlink_metadata(&path).is_err() || is_private_directory(&path, self.uid)
                })
        });
        directories.sort();
        directories.dedup();
        directories
    }

    /// Chooses the trash directory for a file on device `dev` and the `Path=` to record.
    fn trash_directory_for(
        &self,
        path: &Path,
        dev: u64,
        mounts: &[PathBuf],
    ) -> Result<(PathBuf, PathBuf), PlatformError> {
        create_private_directory(&self.home_trash)?;
        let home_dev = fs::metadata(&self.home_trash)
            .map_err(|error| io(format!("the home trash is unreachable: {error}")))?
            .dev();
        if home_dev == dev {
            return Ok((self.home_trash.clone(), path.to_path_buf()));
        }
        let top = volume_top(path, dev, mounts)?;
        let relative = path
            .strip_prefix(&top)
            .map_err(|_| io("the file is outside its volume"))?
            .to_path_buf();
        let shared = top.join(".Trash");
        if is_usable_shared_trash(&shared) {
            let directory = shared.join(self.uid.to_string());
            if create_private_directory(&directory).is_ok()
                && is_private_directory(&directory, self.uid)
            {
                return Ok((directory, relative));
            }
        }
        let directory = top.join(format!(".Trash-{}", self.uid));
        create_private_directory(&directory)?;
        if !is_private_directory(&directory, self.uid) {
            return Err(unsafe_trash(&directory));
        }
        Ok((directory, relative))
    }
}

/// The record that belongs to `…/files/<name>`.
fn info_path_for(trashed: &Path) -> Option<PathBuf> {
    Some(info_file_path(
        &trashed.parent()?.parent()?.join("info"),
        trashed.file_name()?,
    ))
}

fn info_file_path(info: &Path, name: &OsStr) -> PathBuf {
    let mut file_name = name.to_os_string();
    file_name.push(".trashinfo");
    info.join(file_name)
}

/// The record's text, tolerating bytes that are not UTF-8 elsewhere in it. Only a small regular
/// file is read: a link is not followed and a pipe does not block.
fn read_record(path: &Path) -> Option<String> {
    use rustix::fs::OFlags;
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits().cast_signed())
        .open(path)
        .ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_RECORD_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    let fits = u64::try_from(bytes.len()).is_ok_and(|length| length <= MAX_RECORD_BYTES);
    fits.then(|| String::from_utf8_lossy(&bytes).into_owned())
}

/// Renames without ever replacing: on Linux atomically (`RENAME_NOREPLACE`), so a file created
/// at `to` between a check and the rename survives; elsewhere a check precedes the rename.
fn rename_without_replacing(from: &Path, to: &Path) -> Result<(), PlatformError> {
    let exists = || PlatformError::AlreadyExists {
        path: to.display().to_string(),
    };
    #[cfg(target_os = "linux")]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE).map_err(|error| {
            if error == rustix::io::Errno::EXIST {
                exists()
            } else {
                io(format!("the trash item could not be restored: {error}"))
            }
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        if fs::symlink_metadata(to).is_ok() {
            return Err(exists());
        }
        fs::rename(from, to)
            .map_err(|error| io(format!("the trash item could not be restored: {error}")))
    }
}

/// The mount points of this system (all of them, pseudo filesystems included), or none when
/// `/proc/self/mountinfo` is unreadable.
fn read_mount_points() -> Vec<PathBuf> {
    fs::read_to_string("/proc/self/mountinfo")
        .map(|text| crate::mounts::mount_points(&text))
        .unwrap_or_default()
}

/// The "top directory" of the volume holding `path`: the deepest mount point above it (which
/// is right for bind mounts and subvolumes, where `st_dev` is not), else, with no mount table,
/// the highest ancestor on the same device.
fn volume_top(path: &Path, dev: u64, mounts: &[PathBuf]) -> Result<PathBuf, PlatformError> {
    let parent = path
        .parent()
        .ok_or_else(|| io("the root cannot be trashed"))?;
    if let Some(mount) = mounts
        .iter()
        .filter(|mount| parent.starts_with(mount))
        .max_by_key(|mount| mount.components().count())
    {
        return Ok(mount.clone());
    }
    let mut top = parent.to_path_buf();
    while let Some(above) = top.parent() {
        match fs::metadata(above) {
            Ok(metadata) if metadata.dev() == dev => top = above.to_path_buf(),
            _ => break,
        }
    }
    Ok(top)
}

/// A real directory (not a link) owned by `uid` that neither group nor others can write.
fn is_private_directory(path: &Path, uid: u32) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| {
        metadata.is_dir() && metadata.uid() == uid && metadata.mode() & 0o022 == 0
    })
}

fn unsafe_trash(directory: &Path) -> PlatformError {
    io(format!(
        "{} is not a private folder of this user, so it is not used as a trash",
        directory.display()
    ))
}

/// `$topdir/.Trash` may only be used when it is a real directory with the sticky bit.
fn is_usable_shared_trash(directory: &Path) -> bool {
    fs::symlink_metadata(directory).is_ok_and(|metadata| {
        metadata.is_dir() && !metadata.file_type().is_symlink() && metadata.mode() & 0o1000 != 0
    })
}

fn create_private_directory(path: &Path) -> Result<(), PlatformError> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(|error| io(format!("the trash folder could not be created: {error}")))
}

/// Atomically claims `name` (or `name (2)`, `name (3)`, …) by creating its record.
fn claim_name(info: &Path, name: &OsStr) -> Result<(OsString, fs::File), PlatformError> {
    let files = info
        .parent()
        .map(|directory| directory.join("files"))
        .ok_or_else(|| io("malformed trash folder"))?;
    for attempt in 1..10_000_u32 {
        let candidate = if attempt == 1 {
            name.to_os_string()
        } else {
            OsString::from_vec(numbered(name.as_bytes(), attempt))
        };
        if fs::symlink_metadata(files.join(&candidate)).is_ok() {
            continue;
        }
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(info_file_path(info, &candidate))
        {
            Ok(file) => return Ok((candidate, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => {
                return Err(io(format!(
                    "the trash record could not be created: {error}"
                )));
            }
        }
    }
    Err(io("too many trashed files share this name"))
}

/// `report.txt` → `report (2).txt`; `archive` → `archive (2)`.
fn numbered(name: &[u8], number: u32) -> Vec<u8> {
    let suffix = format!(" ({number})");
    let split = name
        .iter()
        .rposition(|&byte| byte == b'.')
        .filter(|&dot| dot > 0)
        .unwrap_or(name.len());
    let mut out = name[..split].to_vec();
    out.extend_from_slice(suffix.as_bytes());
    out.extend_from_slice(&name[split..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uid() -> u32 {
        rustix::process::getuid().as_raw()
    }

    fn trash_in(root: &Path) -> Trash {
        Trash::new(root.join("data"), uid())
    }

    fn volume_trash_name() -> String {
        format!(".Trash-{}", uid())
    }

    fn set_mode(path: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("mode");
    }

    /// A second "volume" with a file on it, and the directory `trash` would use for it.
    fn on_volume(root: &Path) -> (PathBuf, PathBuf) {
        let volume = root.join("usb");
        fs::create_dir_all(&volume).expect("volume");
        let file = volume.join("a.txt");
        fs::write(&file, b"x").expect("fixture");
        (volume, file)
    }

    fn chosen(trash: &Trash, volume: &Path, file: &Path) -> Result<PathBuf, PlatformError> {
        trash
            .trash_directory_for(file, u64::MAX, &[volume.to_path_buf()])
            .map(|(directory, _)| directory)
    }

    #[test]
    fn a_trashed_file_leaves_a_spec_conforming_record_and_can_be_restored() {
        let root = tempfile::tempdir().expect("root");
        let file = root.path().join("My Report 100%.txt");
        fs::write(&file, b"x").expect("fixture");
        let trash = trash_in(root.path());

        let item = trash.trash(&file).expect("trashed");

        assert!(!file.exists());
        assert_eq!(
            item.trashed_path,
            root.path().join("data/Trash/files/My Report 100%.txt")
        );
        let info = fs::read_to_string(
            root.path()
                .join("data/Trash/info/My Report 100%.txt.trashinfo"),
        )
        .expect("record");
        let mut lines = info.lines();
        assert_eq!(lines.next(), Some("[Trash Info]"));
        assert!(lines.next().expect("path").starts_with("Path=/"));
        assert!(info.contains("My%20Report%20100%25.txt"), "{info}");
        let date = info
            .lines()
            .find_map(|l| l.strip_prefix("DeletionDate="))
            .expect("date");
        assert!(
            chrono::NaiveDateTime::parse_from_str(date, "%Y-%m-%dT%H:%M:%S").is_ok(),
            "{date}"
        );
        assert_eq!(trash.original_path(&item.trashed_path), Some(file.clone()));

        trash.restore(&item.trashed_path, &file).expect("restored");

        assert_eq!(fs::read(&file).expect("back"), b"x");
        assert!(
            !root
                .path()
                .join("data/Trash/info/My Report 100%.txt.trashinfo")
                .exists()
        );
    }

    #[test]
    fn name_clashes_get_numbered_and_never_overwrite() {
        let root = tempfile::tempdir().expect("root");
        let trash = trash_in(root.path());
        let mut trashed = Vec::new();
        for content in ["one", "two", "three"] {
            let file = root.path().join("a.txt");
            fs::write(&file, content).expect("fixture");
            trashed.push(trash.trash(&file).expect("trashed").trashed_path);
        }

        let names: Vec<_> = trashed
            .iter()
            .map(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect();
        assert_eq!(names, ["a.txt", "a (2).txt", "a (3).txt"]);
        assert_eq!(fs::read_to_string(&trashed[0]).expect("first"), "one");
        assert_eq!(fs::read_to_string(&trashed[2]).expect("third"), "three");
    }

    #[test]
    fn folders_and_dangling_symlinks_are_trashed_whole_without_following_links() {
        let root = tempfile::tempdir().expect("root");
        let folder = root.path().join("tree");
        fs::create_dir_all(folder.join("sub")).expect("dirs");
        fs::write(folder.join("sub/f"), b"x").expect("fixture");
        let link = root.path().join("dangling");
        std::os::unix::fs::symlink("/definitely/not/there", &link).expect("symlink");
        let trash = trash_in(root.path());

        let folder_item = trash.trash(&folder).expect("folder");
        let link_item = trash.trash(&link).expect("link");

        assert!(folder_item.trashed_path.join("sub/f").is_file());
        assert!(
            fs::symlink_metadata(&link_item.trashed_path)
                .expect("link kept")
                .file_type()
                .is_symlink()
        );
        assert!(!folder.exists() && fs::symlink_metadata(&link).is_err());
    }

    #[test]
    fn restore_never_replaces_something_at_the_original_path() {
        let root = tempfile::tempdir().expect("root");
        let file = root.path().join("a.txt");
        fs::write(&file, b"old").expect("fixture");
        let trash = trash_in(root.path());
        let item = trash.trash(&file).expect("trashed");
        fs::write(&file, b"new").expect("occupy");

        let error = trash
            .restore(&item.trashed_path, &file)
            .expect_err("occupied");

        assert!(matches!(error, PlatformError::AlreadyExists { .. }));
        assert_eq!(fs::read(&file).expect("kept"), b"new");
        assert!(item.trashed_path.exists());
    }

    #[test]
    fn relative_and_missing_paths_are_refused() {
        let root = tempfile::tempdir().expect("root");
        let trash = trash_in(root.path());

        assert!(trash.trash(Path::new("relative.txt")).is_err());
        assert!(matches!(
            trash.trash(&root.path().join("missing")),
            Err(PlatformError::NotFound { .. })
        ));
    }

    #[test]
    fn listing_and_emptying_cover_the_home_trash_and_volume_trashes() {
        let root = tempfile::tempdir().expect("root");
        let trash = trash_in(root.path());
        let kept = root.path().join("a.txt");
        fs::write(&kept, b"x").expect("fixture");
        let item = trash.trash(&kept).expect("trashed");
        // A second volume's `.Trash-$uid`, as a mount point would hold it.
        let volume = root.path().join("usb");
        let other = volume.join(volume_trash_name());
        fs::create_dir_all(other.join("files")).expect("files");
        fs::create_dir_all(other.join("info")).expect("info");
        fs::write(other.join("files/b"), b"y").expect("file");
        fs::write(
            other.join("info/b.trashinfo"),
            "[Trash Info]\nPath=docs/b\nDeletionDate=2026-02-03T04:05:06\n",
        )
        .expect("record");
        fs::write(other.join("info/orphan.trashinfo"), "[Trash Info]\n").expect("orphan");
        let mounts = [volume.clone()];

        let listed = trash.list_in(&mounts);

        assert_eq!(listed.len(), 2);
        let on_volume = listed
            .iter()
            .find(|entry| entry.trashed_path == other.join("files/b"))
            .expect("volume item");
        assert_eq!(on_volume.original_path, Some(volume.join("docs/b")));
        assert_eq!(on_volume.deleted_at.as_deref(), Some("2026-02-03T04:05:06"));
        assert!(
            listed
                .iter()
                .any(|entry| entry.trashed_path == item.trashed_path
                    && entry.original_path.as_deref() == Some(kept.as_path()))
        );

        assert_eq!(trash.empty_in(&mounts).expect("emptied"), 2);

        assert!(trash.list_in(&mounts).is_empty());
        assert!(!other.join("info/orphan.trashinfo").exists());
    }

    #[test]
    fn the_volume_top_is_the_deepest_mount_point_above_the_file() {
        let mounts = [
            PathBuf::from("/"),
            PathBuf::from("/home"),
            PathBuf::from("/home/me/bind"),
            PathBuf::from("/home/me/bindery"),
        ];

        let top = volume_top(Path::new("/home/me/bind/x/file"), 0, &mounts).expect("top");

        assert_eq!(top, PathBuf::from("/home/me/bind"));
        assert_eq!(
            volume_top(Path::new("/home/me/other"), 0, &mounts).expect("top"),
            PathBuf::from("/home")
        );
    }

    #[test]
    fn names_that_are_not_utf8_are_trashed_and_restored() {
        let root = tempfile::tempdir().expect("root");
        let name = OsString::from_vec(b"caf\xe9 \xff.txt".to_vec());
        let file = root.path().join(&name);
        if fs::write(&file, b"x").is_err() {
            return; // the filesystem insists on UTF-8 names (macOS APFS): nothing to test
        }
        let trash = trash_in(root.path());

        let item = trash.trash(&file).expect("trashed");

        assert_eq!(trash.original_path(&item.trashed_path), Some(file.clone()));
        trash.restore(&item.trashed_path, &file).expect("restored");
        assert!(file.exists());
    }

    #[test]
    fn numbering_keeps_the_extension() {
        assert_eq!(numbered(b"a.tar.gz", 2), b"a.tar (2).gz");
        assert_eq!(numbered(b".hidden", 2), b".hidden (2)");
        assert_eq!(numbered(b"dir", 3), b"dir (3)");
    }

    #[test]
    fn the_shared_trash_needs_a_sticky_real_directory() {
        let root = tempfile::tempdir().expect("root");
        let plain = root.path().join(".Trash");
        fs::create_dir(&plain).expect("dir");
        assert!(!is_usable_shared_trash(&plain), "no sticky bit");

        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&plain, fs::Permissions::from_mode(0o1777)).expect("sticky");
        assert!(is_usable_shared_trash(&plain));

        let link = root.path().join("link");
        std::os::unix::fs::symlink(&plain, &link).expect("symlink");
        assert!(!is_usable_shared_trash(&link), "symlinks are refused");
    }

    #[test]
    fn a_relative_record_resolves_against_its_volume_top() {
        let root = tempfile::tempdir().expect("root");
        let directory = root.path().join(volume_trash_name());
        fs::create_dir_all(directory.join("files")).expect("files");
        fs::create_dir_all(directory.join("info")).expect("info");
        fs::write(
            directory.join("info/x.trashinfo"),
            "[Trash Info]\nPath=docs/x\nDeletionDate=2026-01-01T00:00:00\n",
        )
        .expect("record");
        let trash = trash_in(root.path());

        assert_eq!(
            trash.original_path(&directory.join("files/x")),
            Some(root.path().join("docs/x"))
        );
    }

    /// A volume trash on a stick is someone else's data: a link standing in for any of its
    /// folders must not lead listing or purging elsewhere.
    #[test]
    fn a_volume_trash_reached_through_a_link_is_neither_listed_nor_purged() {
        let root = tempfile::tempdir().expect("root");
        let precious = root.path().join("precious");
        fs::create_dir_all(&precious).expect("folder");
        fs::write(precious.join("keep.txt"), b"keep").expect("file");
        let volume = root.path().join("usb");
        fs::create_dir_all(volume.join(volume_trash_name())).expect("trash");
        std::os::unix::fs::symlink(&precious, volume.join(volume_trash_name()).join("files"))
            .expect("link");
        let trash = trash_in(root.path());
        let mounts = [volume.clone()];

        assert!(trash.list_in(&mounts).is_empty());
        assert_eq!(trash.empty_in(&mounts).expect("empty"), 0);
        let purged = trash.purge_in(
            &mounts,
            &[volume.join(volume_trash_name()).join("files/keep.txt")],
        );
        assert_eq!(purged.expect("purge"), 0);
        assert!(precious.join("keep.txt").exists());
    }

    #[test]
    fn a_volume_record_cannot_point_outside_its_volume() {
        let root = tempfile::tempdir().expect("root");
        let volume = root.path().join("usb");
        let directory = volume.join(volume_trash_name());
        fs::create_dir_all(directory.join("files")).expect("files");
        fs::create_dir_all(directory.join("info")).expect("info");
        let trash = trash_in(root.path());
        for (name, recorded) in [
            ("absolute", "/etc/profile.d/x.sh"),
            ("climbing", "../../escape"),
        ] {
            fs::write(directory.join("files").join(name), b"x").expect("file");
            fs::write(
                directory.join(format!("info/{name}.trashinfo")),
                format!("[Trash Info]\nPath={recorded}\n"),
            )
            .expect("record");
            assert_eq!(
                trash.original_path(&directory.join("files").join(name)),
                None
            );
        }
    }

    #[test]
    fn purging_removes_only_the_named_items_of_the_trash() {
        let root = tempfile::tempdir().expect("root");
        let trash = trash_in(root.path());
        let mut items = Vec::new();
        for name in ["a", "b"] {
            let file = root.path().join(name);
            fs::write(&file, b"x").expect("fixture");
            items.push(trash.trash(&file).expect("trashed").trashed_path);
        }
        let outside = root.path().join("outside");
        fs::write(&outside, b"x").expect("fixture");

        let removed = trash
            .purge_in(&[], &[items[0].clone(), outside.clone()])
            .expect("purged");

        assert_eq!(removed, 1);
        assert!(outside.exists() && items[1].exists() && !items[0].exists());
        assert!(!root.path().join("data/Trash/info/a.trashinfo").exists());
    }

    #[test]
    fn a_planted_volume_trash_is_refused() {
        for plant in ["link", "writable"] {
            let root = tempfile::tempdir().expect("root");
            let (volume, file) = on_volume(root.path());
            let directory = volume.join(volume_trash_name());
            if plant == "link" {
                let elsewhere = root.path().join("elsewhere");
                fs::create_dir(&elsewhere).expect("target");
                std::os::unix::fs::symlink(&elsewhere, &directory).expect("link");
            } else {
                fs::create_dir(&directory).expect("trash");
                set_mode(&directory, 0o777);
            }
            let trash = trash_in(root.path());

            assert!(chosen(&trash, &volume, &file).is_err(), "{plant}");
        }
    }

    #[test]
    fn a_volume_trash_owned_by_someone_else_is_refused_and_not_listed() {
        let root = tempfile::tempdir().expect("root");
        let (volume, file) = on_volume(root.path());
        // We own what we create, so to a trash of another user these are planted.
        let other = uid() + 1;
        let directory = volume.join(format!(".Trash-{other}"));
        fs::create_dir_all(directory.join("files")).expect("files");
        fs::write(directory.join("files/x"), b"x").expect("file");
        let trash = Trash::new(root.path().join("data"), other);

        assert!(chosen(&trash, &volume, &file).is_err());
        assert!(trash.list_in(std::slice::from_ref(&volume)).is_empty());
        assert_eq!(trash.empty_in(&[volume]).expect("empty"), 0);
        assert!(directory.join("files/x").exists());
    }

    #[test]
    fn a_planted_shared_trash_folder_falls_back_to_the_private_one() {
        for plant in ["link", "writable"] {
            let root = tempfile::tempdir().expect("root");
            let (volume, file) = on_volume(root.path());
            let shared = volume.join(".Trash");
            fs::create_dir(&shared).expect("shared");
            set_mode(&shared, 0o1777);
            let planted = shared.join(uid().to_string());
            if plant == "link" {
                let elsewhere = root.path().join("elsewhere");
                fs::create_dir(&elsewhere).expect("target");
                std::os::unix::fs::symlink(&elsewhere, &planted).expect("link");
            } else {
                fs::create_dir(&planted).expect("trash");
                set_mode(&planted, 0o777);
            }
            let trash = trash_in(root.path());

            assert_eq!(
                chosen(&trash, &volume, &file).expect("fallback"),
                volume.join(volume_trash_name()),
                "{plant}"
            );
            assert!(
                !trash
                    .trash_directories(std::slice::from_ref(&volume))
                    .contains(&planted),
                "{plant}"
            );
        }
    }

    #[test]
    fn planted_files_or_info_folders_stop_trashing() {
        for (sub, plant) in [("files", "link"), ("info", "link"), ("files", "writable")] {
            let root = tempfile::tempdir().expect("root");
            let (volume, file) = on_volume(root.path());
            let directory = volume.join(volume_trash_name());
            fs::create_dir(&directory).expect("trash");
            set_mode(&directory, 0o700);
            let elsewhere = root.path().join("elsewhere");
            fs::create_dir(&elsewhere).expect("target");
            if plant == "link" {
                std::os::unix::fs::symlink(&elsewhere, directory.join(sub)).expect("link");
            } else {
                fs::create_dir(directory.join(sub)).expect("sub");
                set_mode(&directory.join(sub), 0o777);
            }
            let trash = trash_in(root.path());

            let result = trash.trash_into(&file, &directory, Path::new("a.txt"));

            assert!(result.is_err(), "{sub} {plant}");
            assert!(file.exists());
            assert_eq!(fs::read_dir(&elsewhere).expect("target").count(), 0);
        }
    }

    #[test]
    fn a_record_that_is_not_a_small_regular_file_is_ignored() {
        let root = tempfile::tempdir().expect("root");
        let record = "[Trash Info]\nPath=docs/x\n";
        let real = root.path().join("real");
        fs::write(&real, record).expect("record");
        assert_eq!(read_record(&real).as_deref(), Some(record));

        let link = root.path().join("link");
        std::os::unix::fs::symlink(&real, &link).expect("symlink");
        assert_eq!(read_record(&link), None, "links are not followed");

        let huge = root.path().join("huge");
        fs::write(&huge, record.repeat(4_000)).expect("record");
        assert_eq!(read_record(&huge), None, "oversized");

        let pipe = root.path().join("pipe");
        let made = std::process::Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .expect("mkfifo");
        assert!(made.success());
        // Must return rather than wait for a writer.
        assert_eq!(read_record(&pipe), None);
    }
}
