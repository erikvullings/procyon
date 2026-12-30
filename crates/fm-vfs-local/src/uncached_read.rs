//! Reading a file back from the storage rather than the system's cache, for verifying a copy
//! (task 0495).
//!
//! - macOS: `F_NOCACHE` on the descriptor. Pages the write left cached may still serve reads.
//! - Linux: `posix_fadvise(DONTNEED)` drops the cached pages once they are flushed.
//! - Windows: `FILE_FLAG_NO_BUFFERING`, which takes reads of whole sectors into sector-aligned
//!   memory ([`AlignedReader`]).
//!
//! The file is flushed first everywhere. A flush that fails fails the read: the data may not be
//! on the storage while the cache still shows it, and comparing the cache would prove nothing. A
//! filesystem that cannot flush, or refuses to bypass its cache, is read normally.

use std::fs::File;
use std::io;
use std::path::Path;

use fm_vfs::ProviderReadStream;

/// Flushes `path` and opens it for a read that bypasses the cache.
pub(crate) fn open(path: &Path) -> io::Result<ProviderReadStream> {
    let file = File::open(path)?;
    flush(path, &file)?;
    bypass_cache(path, file)
}

/// Windows flushes only through a handle that may write; a read-only file has none.
#[cfg(windows)]
fn flush(path: &Path, _file: &File) -> io::Result<()> {
    match std::fs::OpenOptions::new().write(true).open(path) {
        Ok(writable) => tolerate_unsupported(writable.sync_all()),
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(not(windows))]
fn flush(_path: &Path, file: &File) -> io::Result<()> {
    tolerate_unsupported(file.sync_all())
}

/// A filesystem without `fsync` is not a failed write.
fn tolerate_unsupported(flushed: io::Result<()>) -> io::Result<()> {
    match flushed {
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput
            ) =>
        {
            Ok(())
        }
        other => other,
    }
}

#[cfg(not(windows))]
fn bypass_cache(_path: &Path, file: File) -> io::Result<ProviderReadStream> {
    #[cfg(target_vendor = "apple")]
    {
        let _ = rustix::fs::fcntl_nocache(&file, true);
    }
    #[cfg(target_os = "linux")]
    {
        let _ = rustix::fs::fadvise(&file, 0, None, rustix::fs::Advice::DontNeed);
    }
    Ok(Box::pin(tokio::fs::File::from_std(file)))
}

#[cfg(windows)]
fn bypass_cache(path: &Path, buffered: File) -> io::Result<ProviderReadStream> {
    use std::os::windows::fs::OpenOptionsExt as _;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_NO_BUFFERING;

    let unbuffered = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_NO_BUFFERING)
        .open(path)
        .map(|file| AlignedReader::new(file, BLOCK))
        // The first read shows whether the volume accepts this alignment.
        .and_then(|mut reader| {
            let first = reader.next_block()?;
            Ok((first, reader))
        });
    match unbuffered {
        Ok((first, reader)) => Ok(stream(first, reader)),
        Err(error) if unbuffered_refused(&error) => {
            Ok(Box::pin(tokio::fs::File::from_std(buffered)))
        }
        // A failing disk or a lost share must not be hidden behind a read from the cache.
        Err(error) => Err(error),
    }
}

/// Whether Windows says this volume cannot read unbuffered (as opposed to failing to read):
/// `ERROR_INVALID_FUNCTION`, `ERROR_NOT_SUPPORTED` or `ERROR_INVALID_PARAMETER`.
#[cfg(any(windows, test))]
fn unbuffered_refused(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::Unsupported || matches!(error.raw_os_error(), Some(1 | 50 | 87))
}

/// Alignment of the buffer and of every read: covers 512-byte and 4 KiB sectors.
#[cfg(any(windows, test))]
const ALIGNMENT: usize = 4096;
#[cfg(windows)]
const BLOCK: usize = 1024 * 1024;

/// Reads `inner` in whole blocks into sector-aligned memory.
#[cfg(any(windows, test))]
struct AlignedReader<R> {
    inner: R,
    buffer: Vec<u8>,
    /// Where the aligned block starts within `buffer`.
    start: usize,
    block: usize,
    ended: bool,
}

#[cfg(any(windows, test))]
impl<R: io::Read> AlignedReader<R> {
    /// `block` must be a multiple of [`ALIGNMENT`].
    fn new(inner: R, block: usize) -> Self {
        let buffer = vec![0_u8; block + ALIGNMENT];
        // The vector is never resized, so the offset stays right.
        let address = buffer.as_ptr() as usize;
        let start = address.next_multiple_of(ALIGNMENT) - address;
        Self {
            inner,
            buffer,
            start,
            block,
            ended: false,
        }
    }

    /// The next bytes of the file, or `None` at its end.
    fn next_block(&mut self) -> io::Result<Option<Vec<u8>>> {
        if self.ended {
            return Ok(None);
        }
        let target = &mut self.buffer[self.start..self.start + self.block];
        let read = loop {
            match self.inner.read(target) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                other => break other?,
            }
        };
        // A length that is not whole sectors is the end of the file, and leaves the position
        // where an unbuffered read is not allowed.
        self.ended = read == 0 || !read.is_multiple_of(ALIGNMENT);
        Ok((read > 0).then(|| target[..read].to_vec()))
    }
}

/// The blocks of `reader` (beginning with the one already read) as an async stream, each read on
/// a blocking thread.
#[cfg(any(windows, test))]
fn stream<R: io::Read + Send + 'static>(
    first: Option<Vec<u8>>,
    reader: AlignedReader<R>,
) -> ProviderReadStream {
    use futures::StreamExt as _;

    let rest = futures::stream::try_unfold(reader, |mut reader| async move {
        let (block, reader) = tokio::task::spawn_blocking(move || {
            let block = reader.next_block();
            (block, reader)
        })
        .await
        .map_err(io::Error::other)?;
        Ok::<_, io::Error>(block?.map(|block| (io::Cursor::new(block), reader)))
    });
    let first = futures::stream::iter(first.map(|block| Ok(io::Cursor::new(block))));
    Box::pin(tokio_util::io::StreamReader::new(Box::pin(
        first.chain(rest),
    )))
}

#[cfg(test)]
mod tests {
    use tokio::io::AsyncReadExt as _;

    use super::*;

    /// Refuses what `FILE_FLAG_NO_BUFFERING` refuses.
    struct Unbuffered {
        data: io::Cursor<Vec<u8>>,
    }

    impl io::Read for Unbuffered {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            assert_eq!(buffer.as_ptr() as usize % ALIGNMENT, 0, "buffer");
            assert_eq!(buffer.len() % ALIGNMENT, 0, "length");
            assert_eq!(self.data.position() % ALIGNMENT as u64, 0, "offset");
            io::Read::read(&mut self.data, buffer)
        }
    }

    #[tokio::test]
    async fn aligned_reads_return_the_file_whatever_its_length() {
        for length in [0, 1, ALIGNMENT, 2 * ALIGNMENT, 5 * ALIGNMENT + 17, 100_000] {
            let data: Vec<u8> = (0..length).map(|index| (index % 251) as u8).collect();
            let reader = AlignedReader::new(
                Unbuffered {
                    data: io::Cursor::new(data.clone()),
                },
                2 * ALIGNMENT,
            );
            let mut read = Vec::new();
            stream(None, reader)
                .read_to_end(&mut read)
                .await
                .expect("reads");
            assert_eq!(read, data, "{length} bytes");
        }
    }

    #[test]
    fn a_failed_flush_fails_unless_the_filesystem_cannot_flush() {
        for kind in [io::ErrorKind::Unsupported, io::ErrorKind::InvalidInput] {
            assert!(tolerate_unsupported(Err(kind.into())).is_ok());
        }
        assert!(tolerate_unsupported(Err(io::Error::other("I/O error"))).is_err());
        assert!(tolerate_unsupported(Err(io::ErrorKind::StorageFull.into())).is_err());
    }

    #[test]
    fn only_a_volume_that_cannot_read_unbuffered_falls_back_to_the_cache() {
        for refused in [1, 50, 87] {
            assert!(unbuffered_refused(&io::Error::from_raw_os_error(refused)));
        }
        // Access denied, a CRC error, a vanished network name.
        for failed in [5, 23, 64] {
            assert!(!unbuffered_refused(&io::Error::from_raw_os_error(failed)));
        }
    }
}
