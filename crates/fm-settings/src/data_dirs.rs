//! Where Procyon keeps its data: the platform folders, or one portable folder (task 0525).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// A file of this name next to the program switches portable mode on.
pub const PORTABLE_MARKER: &str = "portable";
/// The folder portable mode creates next to the program.
pub const PORTABLE_FOLDER: &str = "procyon-data";

static PORTABLE_ROOT: OnceLock<PathBuf> = OnceLock::new();

/// Puts every data folder under `root`. Call once at startup, before anything reads a folder;
/// later calls change nothing.
pub fn use_portable_root(root: PathBuf) {
    let _already_set = PORTABLE_ROOT.set(root);
}

/// The portable folder, when portable mode is on.
#[must_use]
pub fn portable_root() -> Option<&'static Path> {
    PORTABLE_ROOT.get().map(PathBuf::as_path)
}

/// The portable folder asked for: `explicit` (`--data-dir`), or the marker next to `executable`
/// (for a macOS app bundle, next to the bundle).
#[must_use]
pub fn detect_portable_root(explicit: Option<PathBuf>, executable: &Path) -> Option<PathBuf> {
    if explicit.is_some() {
        return explicit;
    }
    let folder = executable.parent()?;
    let beside_bundle = executable
        .ancestors()
        .find(|path| path.extension().is_some_and(|extension| extension == "app"))
        .and_then(Path::parent);
    [Some(folder), beside_bundle]
        .into_iter()
        .flatten()
        .find(|folder| folder.join(PORTABLE_MARKER).is_file())
        .map(|folder| folder.join(PORTABLE_FOLDER))
}

/// Settings and workspaces.
#[must_use]
pub fn config_dir() -> Option<PathBuf> {
    portable_root().map_or_else(dirs::config_dir, |root| Some(root.join("config")))
}

/// Logs and other data.
#[must_use]
pub fn data_dir() -> Option<PathBuf> {
    portable_root().map_or_else(dirs::data_dir, |root| Some(root.join("data")))
}

/// Caches.
#[must_use]
pub fn cache_dir() -> Option<PathBuf> {
    portable_root().map_or_else(dirs::cache_dir, |root| Some(root.join("cache")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flag_wins_and_the_marker_switches_it_on() {
        let root = tempfile::tempdir().expect("temporary directory");
        let executable = root.path().join("procyon");
        assert_eq!(detect_portable_root(None, &executable), None);
        std::fs::write(root.path().join(PORTABLE_MARKER), "").expect("marker");

        assert_eq!(
            detect_portable_root(None, &executable),
            Some(root.path().join(PORTABLE_FOLDER))
        );
        let chosen = root.path().join("elsewhere");
        assert_eq!(
            detect_portable_root(Some(chosen.clone()), &executable),
            Some(chosen)
        );
        let bundled = root.path().join("Procyon.app/Contents/MacOS/procyon");
        assert_eq!(
            detect_portable_root(None, &bundled),
            Some(root.path().join(PORTABLE_FOLDER))
        );
    }
}
