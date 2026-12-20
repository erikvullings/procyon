//! The freedesktop.org Trash specification 1.0 (task 0496).
//!
//! A file is moved to the trash of the volume it lives on, so trashing never copies data:
//! the home trash (`$XDG_DATA_HOME/Trash`) for the home volume, `$topdir/.Trash/$uid` (only
//! when `.Trash` is a real, sticky directory) or `$topdir/.Trash-$uid` on any other volume.
//! Every trashed file gets an `info/<name>.trashinfo` recording where it came from, written
//! *before* the move, so a crash leaves a harmless info file rather than an unrestorable file.
//! Files the desktop's own trash UI (Nautilus, Dolphin) shows are the same files, so restore
//! works from either side.

use std::fs;
use std::io::Write as _;
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use chrono::Local;
use fm_platform::PlatformError;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};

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
        let (directory, recorded_path) = self.trash_directory_for(path, metadata.dev())?;
        let files = directory.join("files");
        let info = directory.join("info");
        for sub in [&files, &info] {
            create_private_directory(sub)?;
        }
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| io("the file name is not valid UTF-8"))?;
        let (unique_name, mut info_file) = claim_name(&info, name)?;
        let trashed_path = files.join(&unique_name);
        let info_path = info.join(format!("{unique_name}.trashinfo"));
        let body = format!(
            "[Trash Info]\nPath={}\nDeletionDate={}\n",
            utf8_percent_encode(&recorded_path.to_string_lossy(), PATH_ENCODE),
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
        if fs::symlink_metadata(original).is_ok() {
            return Err(PlatformError::AlreadyExists {
                path: original.display().to_string(),
            });
        }
        if let Some(parent) = original.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| io(format!("the folder is gone: {error}")))?;
        }
        fs::rename(trashed, original)
            .map_err(|error| io(format!("the trash item could not be restored: {error}")))?;
        if let Some(info) = info_path_for(trashed) {
            let _ = fs::remove_file(info);
        }
        Ok(())
    }

    /// The original location recorded for a trashed file, when its record is intact.
    #[must_use]
    pub fn original_path(&self, trashed: &Path) -> Option<PathBuf> {
        let info = fs::read_to_string(info_path_for(trashed)?).ok()?;
        let recorded = info
            .lines()
            .find_map(|line| line.strip_prefix("Path="))?
            .trim();
        let decoded = percent_decode_str(recorded).decode_utf8().ok()?;
        let path = PathBuf::from(decoded.as_ref());
        if path.is_absolute() {
            return Some(path);
        }
        // Relative to the volume top directory that holds this trash.
        let directory = trashed.parent()?.parent()?;
        let top = if directory.parent()?.file_name()? == ".Trash" {
            directory.parent()?.parent()?
        } else {
            directory.parent()?
        };
        Some(top.join(path))
    }

    /// Chooses the trash directory for a file on device `dev` and the `Path=` to record.
    fn trash_directory_for(
        &self,
        path: &Path,
        dev: u64,
    ) -> Result<(PathBuf, PathBuf), PlatformError> {
        create_private_directory(&self.home_trash)?;
        let home_dev = fs::metadata(&self.home_trash)
            .map_err(|error| io(format!("the home trash is unreachable: {error}")))?
            .dev();
        if home_dev == dev {
            return Ok((self.home_trash.clone(), path.to_path_buf()));
        }
        let top = volume_top(path, dev)?;
        let relative = path
            .strip_prefix(&top)
            .map_err(|_| io("the file is outside its volume"))?
            .to_path_buf();
        let shared = top.join(".Trash");
        if is_usable_shared_trash(&shared) {
            let directory = shared.join(self.uid.to_string());
            if create_private_directory(&directory).is_ok() {
                return Ok((directory, relative));
            }
        }
        let directory = top.join(format!(".Trash-{}", self.uid));
        create_private_directory(&directory)?;
        Ok((directory, relative))
    }
}

/// The record that belongs to `…/files/<name>`.
fn info_path_for(trashed: &Path) -> Option<PathBuf> {
    let name = trashed.file_name()?.to_str()?;
    Some(
        trashed
            .parent()?
            .parent()?
            .join("info")
            .join(format!("{name}.trashinfo")),
    )
}

/// Walks up from `path` while the parent is on the same device: the highest such ancestor is
/// the mount point (the "top directory" of the spec).
fn volume_top(path: &Path, dev: u64) -> Result<PathBuf, PlatformError> {
    let mut top = path
        .parent()
        .ok_or_else(|| io("the root cannot be trashed"))?
        .to_path_buf();
    while let Some(parent) = top.parent() {
        match fs::metadata(parent) {
            Ok(metadata) if metadata.dev() == dev => top = parent.to_path_buf(),
            _ => break,
        }
    }
    Ok(top)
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
fn claim_name(info: &Path, name: &str) -> Result<(String, fs::File), PlatformError> {
    let files = info
        .parent()
        .map(|directory| directory.join("files"))
        .ok_or_else(|| io("malformed trash folder"))?;
    for attempt in 1..10_000_u32 {
        let candidate = if attempt == 1 {
            name.to_owned()
        } else {
            numbered(name, attempt)
        };
        if fs::symlink_metadata(files.join(&candidate)).is_ok() {
            continue;
        }
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(info.join(format!("{candidate}.trashinfo")))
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
fn numbered(name: &str, number: u32) -> String {
    match name.rfind('.').filter(|&dot| dot > 0) {
        Some(dot) => format!("{} ({number}){}", &name[..dot], &name[dot..]),
        None => format!("{name} ({number})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trash_in(root: &Path) -> Trash {
        Trash::new(root.join("data"), 1000)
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
    fn numbering_keeps_the_extension() {
        assert_eq!(numbered("a.tar.gz", 2), "a.tar (2).gz");
        assert_eq!(numbered(".hidden", 2), ".hidden (2)");
        assert_eq!(numbered("dir", 3), "dir (3)");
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
        let directory = root.path().join(".Trash-1000");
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
}
