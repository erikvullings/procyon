//! Video thumbnails from `ffmpegthumbnailer`, when it is installed (task 0501).
//!
//! The program gets the path as one argument, never through a shell, writes into a private
//! temporary folder, and is killed when it takes too long.

use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use fm_platform::{PlatformCapabilities, PlatformError};

const PROGRAM: &str = "ffmpegthumbnailer";
const TIMEOUT: Duration = Duration::from_secs(10);
/// Largest result accepted.
const MAX_OUTPUT_BYTES: u64 = 16 * 1024 * 1024;
const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "mpg", "mpeg", "3gp", "flv",
];

/// Where `program` is on the search path.
fn find_on_path(program: &str, path: Option<OsString>) -> Option<PathBuf> {
    std::env::split_paths(&path?)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(program))
        .find(|candidate| candidate.is_file())
}

fn installed() -> Option<&'static Path> {
    static FOUND: OnceLock<Option<PathBuf>> = OnceLock::new();
    FOUND
        .get_or_init(|| find_on_path(PROGRAM, std::env::var_os("PATH")))
        .as_deref()
}

/// The capability this host offers: thumbnails only with the program installed.
pub(crate) fn capability() -> PlatformCapabilities {
    if installed().is_some() {
        PlatformCapabilities::THUMBNAILS
    } else {
        PlatformCapabilities::empty()
    }
}

/// Whether the program is asked about a file of this name: videos only.
pub(crate) fn is_video(path: &Path) -> bool {
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| {
            VIDEO_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str())
        })
}

pub(crate) fn video_thumbnail(path: &Path, max_size: u32) -> Result<Vec<u8>, PlatformError> {
    let program = installed().ok_or(PlatformError::Unsupported {
        capability: PlatformCapabilities::THUMBNAILS,
    })?;
    run(program.as_os_str(), path, max_size, TIMEOUT)
}

fn run(
    program: &OsStr,
    path: &Path,
    max_size: u32,
    timeout: Duration,
) -> Result<Vec<u8>, PlatformError> {
    let failed = |message: String| PlatformError::Io { message };
    // A relative name could be read as an option or an ffmpeg protocol.
    if !is_video(path) || !path.is_absolute() {
        return Err(PlatformError::Unsupported {
            capability: PlatformCapabilities::THUMBNAILS,
        });
    }
    let folder = tempfile::tempdir().map_err(|error| failed(error.to_string()))?;
    let output = folder.path().join("thumbnail.png");
    let mut child = Command::new(program)
        .arg("-i")
        .arg(path)
        .arg("-o")
        .arg(&output)
        .args(["-s", &max_size.max(1).to_string(), "-c", "png"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| failed(format!("{PROGRAM} could not be run: {error}")))?;
    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|error| failed(error.to_string()))?
        {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(PlatformError::TimedOut {
                message: format!("{PROGRAM} took too long"),
            });
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut bytes = Vec::new();
    if status.success()
        && let Ok(file) = std::fs::File::open(&output)
    {
        file.take(MAX_OUTPUT_BYTES)
            .read_to_end(&mut bytes)
            .map_err(|error| failed(error.to_string()))?;
    }
    if bytes.is_empty() {
        return Err(failed(format!("{PROGRAM} produced no thumbnail")));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    /// A stand-in for the program: a script run with the same arguments.
    fn script(folder: &Path, body: &str) -> PathBuf {
        let path = folder.join(PROGRAM);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write script");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        path
    }

    #[test]
    fn the_output_of_the_program_is_returned_and_the_path_stays_one_argument() {
        let folder = tempfile::tempdir().expect("folder");
        let program = script(folder.path(), r#"printf '%s|%s|%s' "$2" "$6" "$#" > "$4""#);
        let video = folder.path().join("a $(touch owned) film.mkv");

        let bytes = run(program.as_os_str(), &video, 128, TIMEOUT).expect("thumbnail");

        assert_eq!(
            String::from_utf8(bytes).expect("utf8"),
            format!("{}|128|8", video.display())
        );
    }

    #[test]
    fn failure_a_hang_and_other_files_give_no_thumbnail() {
        let folder = tempfile::tempdir().expect("folder");
        let video = folder.path().join("film.webm");
        let failing = script(folder.path(), "exit 1");
        assert!(run(failing.as_os_str(), &video, 64, TIMEOUT).is_err());
        let hanging = script(folder.path(), "exec sleep 30");
        let started = Instant::now();
        assert!(run(hanging.as_os_str(), &video, 64, Duration::from_millis(200)).is_err());
        assert!(started.elapsed() < Duration::from_secs(10));
        for other in [folder.path().join("notes.txt"), PathBuf::from("film.mp4")] {
            assert!(matches!(
                run(hanging.as_os_str(), &other, 64, TIMEOUT),
                Err(PlatformError::Unsupported { .. })
            ));
        }
    }

    #[test]
    fn the_program_is_found_only_in_absolute_folders_of_the_search_path() {
        let folder = tempfile::tempdir().expect("folder");
        let program = script(folder.path(), "exit 0");
        let search = std::env::join_paths([Path::new("relative"), folder.path()]).expect("join");
        assert_eq!(find_on_path(PROGRAM, Some(search)), Some(program));
        assert_eq!(find_on_path("no-such-program", None), None);
    }
}
