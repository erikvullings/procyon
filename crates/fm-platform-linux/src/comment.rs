//! A file's comment in the `user.xdg.comment` extended attribute, which Dolphin and Baloo show
//! too (task 0496).

use std::path::Path;

use fm_platform::PlatformError;

const COMMENT: &str = "user.xdg.comment";
/// Errno of "no such attribute" (`ENODATA` on Linux, `ENOATTR` on Apple and BSD).
#[cfg(target_os = "linux")]
const NO_ATTRIBUTE: i32 = 61;
#[cfg(not(target_os = "linux"))]
const NO_ATTRIBUTE: i32 = 93;

fn failure(path: &Path, error: &std::io::Error) -> PlatformError {
    if error.kind() == std::io::ErrorKind::NotFound {
        PlatformError::NotFound {
            path: path.display().to_string(),
        }
    } else {
        PlatformError::Io {
            message: format!("the comment could not be accessed: {error}"),
        }
    }
}

pub(crate) fn read(path: &Path) -> Result<Option<String>, PlatformError> {
    match xattr::get(path, COMMENT) {
        Ok(value) => Ok(value.map(|bytes| String::from_utf8_lossy(&bytes).into_owned())),
        // A file system without extended attributes holds no comments.
        Err(error) if error.kind() == std::io::ErrorKind::Unsupported => Ok(None),
        Err(error) => Err(failure(path, &error)),
    }
}

pub(crate) fn write(path: &Path, comment: Option<&str>) -> Result<(), PlatformError> {
    let written = match comment.filter(|text| !text.is_empty()) {
        Some(text) => xattr::set(path, COMMENT, text.as_bytes()),
        None => match xattr::remove(path, COMMENT) {
            Err(error) if error.raw_os_error() == Some(NO_ATTRIBUTE) => Ok(()),
            other => other,
        },
    };
    written.map_err(|error| failure(path, &error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comment_round_trips_and_clears() {
        let folder = tempfile::tempdir().expect("folder");
        let file = folder.path().join("a.txt");
        std::fs::write(&file, b"x").expect("file");
        // Some file systems (an old tmpfs) keep no user attributes.
        if write(&file, Some("näive \"note\"\nsecond line")).is_err() {
            return;
        }

        assert_eq!(
            read(&file).expect("read"),
            Some("näive \"note\"\nsecond line".to_owned())
        );
        write(&file, None).expect("cleared");
        assert_eq!(read(&file).expect("read"), None);
        write(&file, Some("")).expect("clearing twice");
    }

    #[test]
    fn a_missing_file_is_not_found() {
        let folder = tempfile::tempdir().expect("folder");
        assert!(matches!(
            write(&folder.path().join("missing"), Some("x")),
            Err(PlatformError::NotFound { .. })
        ));
    }
}
