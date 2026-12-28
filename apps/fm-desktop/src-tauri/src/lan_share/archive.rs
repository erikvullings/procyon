//! A folder as a ZIP stream, built while it is being sent.

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use tokio::io::DuplexStream;
use tokio_util::io::SyncIoBridge;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// Deepest a folder is followed.
const MAX_DEPTH: usize = 64;

/// The ZIP of `folder`, its entries under `name`, and whether all of it was written. Symbolic
/// links are left out. Files are stored uncompressed: the local network is faster than
/// compressing them.
///
/// A failed ZIP may still look whole (the writer closes it when dropped), so the caller must
/// fail the download on `false`.
pub(super) fn zip_folder(
    folder: PathBuf,
    name: String,
    buffer: usize,
) -> (DuplexStream, impl Future<Output = bool> + Send) {
    let (into, from) = tokio::io::duplex(buffer);
    let into = SyncIoBridge::new(into);
    let writer = tokio::task::spawn_blocking(move || {
        write_zip(into, &folder, &name)
            .inspect_err(|error| tracing::debug!(%error, "a shared folder was not sent completely"))
            .is_ok()
    });
    (from, async { writer.await.unwrap_or(false) })
}

fn write_zip(into: impl Write, folder: &Path, name: &str) -> io::Result<()> {
    let mut zip = ZipWriter::new_stream(into);
    add(&mut zip, folder, name, 0)?;
    zip.finish()?.flush()
}

fn add<W: Write>(
    zip: &mut ZipWriter<zip::write::StreamWriter<W>>,
    folder: &Path,
    prefix: &str,
    depth: usize,
) -> io::Result<()> {
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .large_file(true);
    zip.add_directory(format!("{prefix}/"), options)?;
    let mut entries: Vec<_> = std::fs::read_dir(folder)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let kind = entry.file_type()?;
        let name = format!("{prefix}/{}", entry.file_name().to_string_lossy());
        if kind.is_dir() && depth < MAX_DEPTH {
            add(zip, &entry.path(), &name, depth + 1)?;
        } else if kind.is_file() {
            zip.start_file(name, options)?;
            io::copy(&mut File::open(entry.path())?, zip)?;
        }
    }
    Ok(())
}
