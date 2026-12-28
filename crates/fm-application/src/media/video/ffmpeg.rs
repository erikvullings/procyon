//! Turning audio the web view cannot play into AAC with the person's own `ffmpeg` (opt-in).
//!
//! `ffmpeg` only ever sees bytes on its standard input and output: no file names, no shell,
//! and only the `pipe` protocol.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

use crate::error::ApplicationError;

const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_OUTPUT_BYTES: u64 = 16 * 1024 * 1024;

#[cfg(windows)]
const PROGRAM: &str = "ffmpeg.exe";
#[cfg(not(windows))]
const PROGRAM: &str = "ffmpeg";

/// The absolute path of `ffmpeg`, from the absolute entries of `PATH`.
pub(super) fn find() -> Option<PathBuf> {
    let listed = std::env::var_os("PATH").unwrap_or_default();
    let mut folders: Vec<PathBuf> = std::env::split_paths(&listed).collect();
    // Applications started from the Finder do not get the shell's PATH.
    if cfg!(target_os = "macos") {
        folders.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    }
    find_in(&folders)
}

fn find_in(folders: &[PathBuf]) -> Option<PathBuf> {
    folders
        .iter()
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(PROGRAM))
        .find(|candidate| candidate.is_file())
}

fn failed(reason: &str) -> ApplicationError {
    ApplicationError::InvalidRequest(format!("ffmpeg could not convert the audio: {reason}"))
}

/// Encodes the elementary stream `input` of `format` (`ac3`, `eac3`, `dts` or `mp3`) as stereo AAC
/// frames without their ADTS headers. Dropping the future kills the process.
pub(super) async fn transcode_to_aac(
    program: &Path,
    format: &str,
    sample_rate: u32,
    input: Vec<u8>,
) -> Result<Vec<Vec<u8>>, ApplicationError> {
    let rate = sample_rate.to_string();
    let mut command = Command::new(program);
    command
        .args(["-hide_banner", "-loglevel", "error"])
        .args(["-protocol_whitelist", "pipe", "-f", format, "-i", "pipe:0"])
        .args(["-vn", "-sn", "-dn", "-c:a", "aac", "-b:a", "192k"])
        .args(["-ac", "2", "-ar", &rate, "-f", "adts", "pipe:1"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // no console window
    let mut child = command.spawn().map_err(|_| failed("it did not start"))?;
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(failed("no pipes"));
    };
    let work = async {
        let write = async move {
            // A converter that stops reading early is judged by its exit status.
            let _ = stdin.write_all(&input).await;
        };
        let mut output = Vec::new();
        let mut limited = stdout.take(MAX_OUTPUT_BYTES);
        let (_, read) = tokio::join!(write, limited.read_to_end(&mut output));
        read.map_err(|_| failed("its output could not be read"))?;
        let status = child.wait().await.map_err(|_| failed("it was lost"))?;
        if !status.success() {
            return Err(failed("it reported an error"));
        }
        Ok(output)
    };
    let output = tokio::time::timeout(TIMEOUT, work)
        .await
        .map_err(|_| failed("it took too long"))??;
    Ok(adts_frames(&output))
}

/// The raw AAC frames of an ADTS stream.
fn adts_frames(mut data: &[u8]) -> Vec<Vec<u8>> {
    let mut frames = Vec::new();
    while let Some(header) = data.get(..7) {
        if header[0] != 0xFF || header[1] & 0xF0 != 0xF0 {
            break;
        }
        let length = usize::from(header[3] & 3) << 11
            | usize::from(header[4]) << 3
            | usize::from(header[5] >> 5);
        let skip = if header[1] & 1 == 1 { 7 } else { 9 };
        let Some(frame) = data.get(skip..length) else {
            break;
        };
        frames.push(frame.to_vec());
        data = &data[length..];
    }
    frames
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_path_entries_are_never_searched() {
        assert_eq!(find_in(&[PathBuf::from("."), PathBuf::from("bin")]), None);
        let folder = tempfile::tempdir().expect("temp dir");
        std::fs::write(folder.path().join(PROGRAM), b"").expect("write");
        assert_eq!(
            find_in(&[folder.path().to_path_buf()]),
            Some(folder.path().join(PROGRAM))
        );
    }

    #[test]
    fn adts_headers_are_removed_and_a_cut_frame_is_dropped() {
        // Two frames of three payload bytes, then half a frame.
        let frame = [0xFF, 0xF1, 0x4C, 0x80, 0x01, 0x5F, 0xFC, 1, 2, 3];
        let data = [&frame[..], &frame[..], &frame[..8]].concat();
        assert_eq!(adts_frames(&data), vec![vec![1, 2, 3], vec![1, 2, 3]]);
    }
}
