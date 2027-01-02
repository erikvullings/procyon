//! Reading the lines of a file of any size, with a limit on what is held of one line.

use std::io::{self, BufRead};

/// Longest line looked into; the semantic index reads lines up to the same size.
pub(crate) const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;

/// A line as [`next_line`] found it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Line {
    /// Bytes in the file, its line end included.
    pub(crate) len: u64,
    /// Whether it ends with a newline.
    pub(crate) terminated: bool,
    /// Whether it is longer than [`MAX_LINE_BYTES`]; then the buffer holds only its start.
    pub(crate) too_long: bool,
}

/// Reads the next line into `buffer`, without its `\n`. `None` at the end of the file.
pub(crate) fn next_line(
    reader: &mut impl BufRead,
    buffer: &mut Vec<u8>,
    max_bytes: usize,
) -> io::Result<Option<Line>> {
    buffer.clear();
    let mut line = Line {
        len: 0,
        terminated: false,
        too_long: false,
    };
    loop {
        let available = match reader.fill_buf() {
            Ok(available) => available,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if available.is_empty() {
            return Ok((line.len > 0).then_some(line));
        }
        let end = available.iter().position(|byte| *byte == b'\n');
        let content = &available[..end.unwrap_or(available.len())];
        let room = max_bytes - buffer.len();
        line.too_long |= content.len() > room;
        buffer.extend_from_slice(&content[..content.len().min(room)]);
        let used = content.len() + usize::from(end.is_some());
        line.len += used as u64;
        reader.consume(used);
        if end.is_some() {
            line.terminated = true;
            return Ok(Some(line));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_keep_their_length_and_long_ones_are_cut() {
        // A small read buffer, so lines span several reads.
        let mut reader = io::BufReader::with_capacity(3, &b"abcd\n\nabcdefgh\r\nend"[..]);
        let mut buffer = Vec::new();
        let mut seen = Vec::new();
        while let Some(line) = next_line(&mut reader, &mut buffer, 6).expect("read") {
            seen.push((
                String::from_utf8_lossy(&buffer).into_owned(),
                line.len,
                line.terminated,
                line.too_long,
            ));
        }
        assert_eq!(
            seen,
            [
                ("abcd".to_owned(), 5, true, false),
                (String::new(), 1, true, false),
                ("abcdef".to_owned(), 10, true, true),
                ("end".to_owned(), 3, false, false),
            ]
        );
    }
}
