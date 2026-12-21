//! Provider-neutral streaming content search and binary sniffing (task 0088).
//!
//! [`search_content`] scans any [`tokio::io::AsyncRead`] line-by-line without ever buffering the
//! whole file, so it works uniformly for every provider that supports [`crate::ProviderCapabilities::READ`]
//! (no [`crate::ProviderCapabilities::RANDOM_ACCESS`] required). It is intentionally generic over
//! the reader rather than tied to [`crate::FileSystemProvider`] so a future directory-wide content
//! search (task 0089) can reuse it per matched file.

use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE};
use regex::bytes::Regex;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio_util::sync::CancellationToken;

use crate::VfsError;

/// Bytes read per underlying `AsyncRead::read` call.
const READ_CHUNK_BYTES: usize = 64 * 1024;

/// Safety cap on how many bytes accumulate before a line delimiter (`\n`) is found. Pathological
/// single-line files (e.g. minified content) are split at this boundary as a synthetic line break
/// rather than growing the buffer unbounded; the synthetic split does not advance `line_number`.
const MAX_LINE_BYTES: usize = 4 * 1024 * 1024;

/// How often (in underlying reads) cancellation is polled.
const CANCELLATION_CHECK_INTERVAL_READS: u32 = 64;

/// UTF-16/UTF-32 byte-order marks. Files with these leading bytes are legitimately text (e.g.
/// Windows-authored `.xml`/`.xsd` are often saved as UTF-16) even though every ASCII-range
/// character is followed (or preceded) by a NUL byte, so they must be exempted from the NUL-byte
/// heuristic below rather than misdetected as binary.
const UTF16_LE_BOM: &[u8] = &[0xFF, 0xFE];
const UTF16_BE_BOM: &[u8] = &[0xFE, 0xFF];
const UTF32_LE_BOM: &[u8] = &[0xFF, 0xFE, 0x00, 0x00];
const UTF32_BE_BOM: &[u8] = &[0x00, 0x00, 0xFE, 0xFF];

/// Sniffs whether a byte sample looks like non-text (binary) content.
///
/// Uses the same NUL-byte heuristic convention as other file managers (spec/task 0088): text-like
/// content essentially never contains a NUL byte, while most binary formats do within their first
/// bytes. A leading UTF-16/UTF-32 BOM is exempted from this check since that encoding legitimately
/// puts a NUL byte around every ASCII-range character.
#[must_use]
pub fn looks_like_binary(sample: &[u8]) -> bool {
    if sample.starts_with(UTF32_LE_BOM)
        || sample.starts_with(UTF32_BE_BOM)
        || sample.starts_with(UTF16_LE_BOM)
        || sample.starts_with(UTF16_BE_BOM)
    {
        return false;
    }
    if bomless_utf16(sample).is_some() {
        return false;
    }
    sample.contains(&0)
}

/// Whether `sample` is UTF-16 without a byte order mark (task 0503): mostly-ASCII text then has a
/// zero in every other byte, so one parity of offsets is full of zeros and the other has none.
/// Needs a sample long enough to tell (a few bytes with one NUL are just binary), and ignores a
/// lone trailing byte.
const MIN_UTF16_SAMPLE_BYTES: usize = 16;

pub(crate) fn bomless_utf16(sample: &[u8]) -> Option<&'static Encoding> {
    let window = &sample[..sample.len().min(4096) & !1];
    if window.len() < MIN_UTF16_SAMPLE_BYTES {
        return None;
    }
    let (mut even_zeros, mut odd_zeros) = (0_usize, 0_usize);
    for pair in window.as_chunks::<2>().0 {
        even_zeros += usize::from(pair[0] == 0);
        odd_zeros += usize::from(pair[1] == 0);
    }
    let units = window.len() / 2;
    // At least 30 % of the units have a zero high (or low) byte, and the other byte is rarely
    // zero: a binary file with scattered NULs does not have that shape.
    let (zeros, others) = (even_zeros.max(odd_zeros), even_zeros.min(odd_zeros));
    if zeros * 10 < units * 3 || others * 20 > units {
        return None;
    }
    // The zero high bytes of little endian text sit on odd offsets, of big endian on even ones.
    Some(if even_zeros > odd_zeros {
        UTF_16BE
    } else {
        UTF_16LE
    })
}

/// A validated, ready-to-run content-search query.
#[derive(Debug, Clone)]
pub enum ContentQuery {
    /// Plain substring search. Case-insensitive matching folds ASCII letters only (documented
    /// limitation: non-ASCII case folding is not attempted, which keeps byte offsets exact since
    /// ASCII case-folding never changes a byte's length, unlike full Unicode case folding).
    Substring {
        /// The literal text to search for.
        needle: String,
        /// Whether comparison is case-sensitive.
        case_sensitive: bool,
        /// Whether a match must be flanked by non-word bytes (or line start/end); uses an
        /// ASCII-only word-byte definition (alphanumeric or `_`), consistent with the ASCII-only
        /// case folding documented above.
        whole_word: bool,
    },
    /// A pre-validated regular expression, matched independently against each line's raw bytes.
    Regex(Box<Regex>),
}

/// A query string that failed validation before any I/O started.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum ContentQueryError {
    /// The query was empty after trimming.
    #[error("search query must not be empty")]
    EmptyQuery,
    /// The regular expression failed to compile.
    #[error("invalid regular expression: {0}")]
    InvalidPattern(String),
}

impl ContentQuery {
    /// Validates and builds a query, mirroring the "regex opt-in and validated before use"
    /// convention already used for multi-rename (task 0072).
    pub fn new(
        query: &str,
        regex: bool,
        case_sensitive: bool,
        whole_word: bool,
    ) -> Result<Self, ContentQueryError> {
        if query.is_empty() {
            return Err(ContentQueryError::EmptyQuery);
        }
        if regex {
            let pattern = if case_sensitive {
                query.to_owned()
            } else {
                format!("(?i){query}")
            };
            let pattern = if whole_word {
                format!(r"\b(?:{pattern})\b")
            } else {
                pattern
            };
            Regex::new(&pattern)
                .map(|regex| Self::Regex(Box::new(regex)))
                .map_err(|error| ContentQueryError::InvalidPattern(error.to_string()))
        } else {
            Ok(Self::Substring {
                needle: query.to_owned(),
                case_sensitive,
                whole_word,
            })
        }
    }

    /// Returns the non-overlapping `(start, end)` byte ranges within `line` that match.
    fn find_all(&self, line: &[u8]) -> Vec<(usize, usize)> {
        match self {
            Self::Substring {
                needle,
                case_sensitive,
                whole_word,
            } => find_substring_matches(line, needle.as_bytes(), *case_sensitive, *whole_word),
            Self::Regex(regex) => regex
                .find_iter(line)
                .map(|m| (m.start(), m.end()))
                .collect(),
        }
    }
}

/// ASCII-only word-byte definition used by whole-word substring matching (see
/// [`ContentQuery::Substring`]'s `whole_word` docs).
fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn find_substring_matches(
    haystack: &[u8],
    needle: &[u8],
    case_sensitive: bool,
    whole_word: bool,
) -> Vec<(usize, usize)> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return Vec::new();
    }
    let mut matches = Vec::new();
    let mut start = 0;
    while start + needle.len() <= haystack.len() {
        let window = &haystack[start..start + needle.len()];
        let is_match = if case_sensitive {
            window == needle
        } else {
            window.eq_ignore_ascii_case(needle)
        };
        if is_match {
            let end = start + needle.len();
            let boundary_ok = !whole_word
                || ((start == 0 || !is_word_byte(haystack[start - 1]))
                    && (end == haystack.len() || !is_word_byte(haystack[end])));
            if boundary_ok {
                matches.push((start, end));
            }
            start += needle.len();
        } else {
            start += 1;
        }
    }
    matches
}

/// One content-search match location.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContentMatch {
    /// 1-based line number the match was found on.
    pub line_number: u64,
    /// Absolute byte offset (from the start of the file) of the match's first byte.
    pub match_start: u64,
    /// Length of the match in bytes.
    pub match_len: u32,
}

/// Result of a bounded content search.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ContentSearchOutcome {
    /// Matches found, in file order, up to `max_matches`.
    pub matches: Vec<ContentMatch>,
    /// `true` when `max_matches` was reached before the reader was exhausted.
    pub truncated: bool,
}

/// Scans `reader` for `query`, never buffering more than [`MAX_LINE_BYTES`] at once.
///
/// Stops early once `max_matches` matches are collected (`truncated` is then `true`), or when
/// `cancellation` is triggered (returns [`VfsError::Cancelled`]).
pub async fn search_content<R>(
    reader: R,
    query: &ContentQuery,
    max_matches: usize,
    cancellation: &CancellationToken,
) -> Result<ContentSearchOutcome, VfsError>
where
    R: AsyncRead + Unpin,
{
    search_content_in(reader, query, max_matches, cancellation, UTF_8).await
}

/// [`search_content`] for a file in `encoding` (task 0503). Lines are split on the encoding's own
/// line feed (a 2-byte unit in UTF-16), each line is decoded before matching, and every match
/// offset and length is still reported in bytes of the file, so a viewer can seek to it.
pub async fn search_content_in<R>(
    mut reader: R,
    query: &ContentQuery,
    max_matches: usize,
    cancellation: &CancellationToken,
    encoding: &'static Encoding,
) -> Result<ContentSearchOutcome, VfsError>
where
    R: AsyncRead + Unpin,
{
    let layout = LineLayout::of(encoding);
    let mut matches = Vec::new();
    let mut truncated = false;
    let mut carry: Vec<u8> = Vec::new();
    let mut file_offset: u64 = 0;
    let mut line_number: u64 = 1;
    let mut read_buf = vec![0_u8; READ_CHUNK_BYTES];
    let mut reads_since_check: u32 = 0;

    'outer: loop {
        let read = reader
            .read(&mut read_buf)
            .await
            .map_err(|error| VfsError::Io {
                message: error.to_string(),
            })?;
        let eof = read == 0;
        carry.extend_from_slice(&read_buf[..read]);

        loop {
            if let Some(pos) = layout.find_line_feed(&carry) {
                let mut line: Vec<u8> = carry.drain(..pos + layout.unit).collect();
                line.truncate(pos);
                if line.ends_with(&layout.carriage_return()) {
                    line.truncate(line.len() - layout.unit);
                }
                let line_len_with_terminator = (pos + layout.unit) as u64;
                scan_line(
                    &line,
                    encoding,
                    file_offset,
                    line_number,
                    query,
                    max_matches,
                    &mut matches,
                    &mut truncated,
                );
                file_offset += line_len_with_terminator;
                line_number += 1;
                if truncated {
                    break 'outer;
                }
            } else if carry.len() >= MAX_LINE_BYTES {
                // A synthetic split must not cut a code unit in half.
                let cut = carry.len() - carry.len() % layout.unit;
                let chunk: Vec<u8> = carry.drain(..cut).collect();
                let chunk_len = chunk.len() as u64;
                scan_line(
                    &chunk,
                    encoding,
                    file_offset,
                    line_number,
                    query,
                    max_matches,
                    &mut matches,
                    &mut truncated,
                );
                file_offset += chunk_len;
                if truncated {
                    break 'outer;
                }
            } else {
                break;
            }
        }

        if eof {
            break;
        }

        reads_since_check += 1;
        if reads_since_check >= CANCELLATION_CHECK_INTERVAL_READS {
            reads_since_check = 0;
            if cancellation.is_cancelled() {
                return Err(VfsError::Cancelled);
            }
        }
    }

    if !truncated && !carry.is_empty() {
        scan_line(
            &carry,
            encoding,
            file_offset,
            line_number,
            query,
            max_matches,
            &mut matches,
            &mut truncated,
        );
    }

    Ok(ContentSearchOutcome { matches, truncated })
}

/// How an encoding lays out line feeds: the width of a code unit and, for UTF-16, its byte order.
struct LineLayout {
    unit: usize,
    big_endian: bool,
}

impl LineLayout {
    fn of(encoding: &'static Encoding) -> Self {
        if encoding == UTF_16LE {
            Self {
                unit: 2,
                big_endian: false,
            }
        } else if encoding == UTF_16BE {
            Self {
                unit: 2,
                big_endian: true,
            }
        } else {
            // Every other supported encoding keeps `\n` as the single byte 0x0A, and never uses
            // that byte inside a multi-byte character.
            Self {
                unit: 1,
                big_endian: false,
            }
        }
    }

    fn code_unit(&self, value: u8) -> Vec<u8> {
        match (self.unit, self.big_endian) {
            (1, _) => vec![value],
            (_, false) => vec![value, 0],
            (_, true) => vec![0, value],
        }
    }

    fn carriage_return(&self) -> Vec<u8> {
        self.code_unit(b'\r')
    }

    /// Byte index of the first line feed code unit, aligned to the code unit width.
    fn find_line_feed(&self, bytes: &[u8]) -> Option<usize> {
        let line_feed = self.code_unit(b'\n');
        bytes
            .chunks_exact(self.unit)
            .position(|unit| unit == line_feed.as_slice())
            .map(|index| index * self.unit)
    }
}

#[allow(clippy::too_many_arguments)]
fn scan_line(
    line: &[u8],
    encoding: &'static Encoding,
    line_start_offset: u64,
    line_number: u64,
    query: &ContentQuery,
    max_matches: usize,
    matches: &mut Vec<ContentMatch>,
    truncated: &mut bool,
) {
    let found = if encoding == UTF_8 {
        query.find_all(line)
    } else {
        // Match on the decoded text and map each match back to the bytes it came from.
        let decoded = DecodedLine::new(line, encoding);
        query
            .find_all(decoded.text.as_bytes())
            .into_iter()
            .map(|(start, end)| decoded.source_range(start, end))
            .collect()
    };
    for (start, end) in found {
        if matches.len() >= max_matches {
            *truncated = true;
            return;
        }
        matches.push(ContentMatch {
            line_number,
            match_start: line_start_offset + start as u64,
            match_len: (end - start) as u32,
        });
    }
}

/// A line decoded to UTF-8 with, for every character, the source bytes it was decoded from.
struct DecodedLine {
    text: String,
    /// UTF-8 byte offset of each character, plus the text length at the end.
    text_starts: Vec<usize>,
    /// Source byte offset where each character starts, plus the line length at the end.
    source_starts: Vec<usize>,
}

impl DecodedLine {
    /// Feeds the decoder one byte at a time, so each decoded character is tied to its bytes.
    fn new(line: &[u8], encoding: &'static Encoding) -> Self {
        let mut decoder = encoding.new_decoder_without_bom_handling();
        let mut text = String::with_capacity(line.len());
        let mut text_starts = Vec::with_capacity(line.len() + 1);
        let mut source_starts = Vec::with_capacity(line.len() + 1);
        let mut char_start = 0;
        for (index, byte) in line.iter().enumerate() {
            let before = text.len();
            // `decode_to_string` writes only into spare capacity, so make room for one byte.
            text.reserve(decoder.max_utf8_buffer_length(1).unwrap_or(16));
            let _ = decoder.decode_to_string(&[*byte], &mut text, false);
            for (offset, _) in text[before..].char_indices() {
                text_starts.push(before + offset);
                source_starts.push(char_start);
            }
            if text.len() > before {
                char_start = index + 1;
            }
        }
        let before = text.len();
        text.reserve(decoder.max_utf8_buffer_length(0).unwrap_or(16));
        let _ = decoder.decode_to_string(&[], &mut text, true);
        for (offset, _) in text[before..].char_indices() {
            text_starts.push(before + offset);
            source_starts.push(char_start);
        }
        text_starts.push(text.len());
        source_starts.push(line.len());
        Self {
            text,
            text_starts,
            source_starts,
        }
    }

    /// The source byte range of the decoded range `start..end` (UTF-8 offsets into `text`).
    fn source_range(&self, start: usize, end: usize) -> (usize, usize) {
        let first = self.text_starts.partition_point(|&at| at < start);
        let last = self.text_starts.partition_point(|&at| at < end);
        (self.source_starts[first], self.source_starts[last])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(text: &str) -> ContentQuery {
        ContentQuery::new(text, false, false, false).expect("valid substring query")
    }

    #[tokio::test]
    async fn finds_matches_across_multiple_lines() {
        let content = b"the quick brown fox\njumps over\nthe lazy fox\n".to_vec();
        let outcome = search_content(
            content.as_slice(),
            &query("fox"),
            100,
            &CancellationToken::new(),
        )
        .await
        .expect("search must succeed");
        assert_eq!(outcome.matches.len(), 2);
        assert_eq!(outcome.matches[0].line_number, 1);
        assert_eq!(outcome.matches[0].match_start, 16);
        assert_eq!(outcome.matches[1].line_number, 3);
        assert!(!outcome.truncated);
    }

    #[tokio::test]
    async fn matches_on_a_final_line_without_a_trailing_newline() {
        let content = b"alpha\nbeta".to_vec();
        let outcome = search_content(
            content.as_slice(),
            &query("beta"),
            100,
            &CancellationToken::new(),
        )
        .await
        .expect("search must succeed");
        assert_eq!(outcome.matches.len(), 1);
        assert_eq!(outcome.matches[0].line_number, 2);
        assert_eq!(outcome.matches[0].match_start, 6);
    }

    #[tokio::test]
    async fn case_insensitive_search_folds_ascii_only() {
        let content = b"Hello World\n".to_vec();
        let outcome = search_content(
            content.as_slice(),
            &query("WORLD"),
            100,
            &CancellationToken::new(),
        )
        .await
        .expect("search must succeed");
        assert_eq!(outcome.matches.len(), 1);
        assert_eq!(outcome.matches[0].match_start, 6);
    }

    #[tokio::test]
    async fn case_sensitive_search_rejects_a_different_case() {
        let content = b"Hello World\n".to_vec();
        let query = ContentQuery::new("world", false, true, false).expect("valid query");
        let outcome = search_content(content.as_slice(), &query, 100, &CancellationToken::new())
            .await
            .expect("search must succeed");
        assert!(outcome.matches.is_empty());
    }

    #[tokio::test]
    async fn regex_query_matches_per_line() {
        let content = b"cat\ncar\ncow\n".to_vec();
        let regex_query = ContentQuery::new(r"^ca", true, true, false).expect("valid regex");
        let outcome = search_content(
            content.as_slice(),
            &regex_query,
            100,
            &CancellationToken::new(),
        )
        .await
        .expect("search must succeed");
        assert_eq!(outcome.matches.len(), 2);
        assert_eq!(outcome.matches[0].line_number, 1);
        assert_eq!(outcome.matches[1].line_number, 2);
    }

    #[tokio::test]
    async fn invalid_regex_is_rejected_before_any_scan() {
        let error = ContentQuery::new("(unterminated", true, true, false).expect_err("must reject");
        assert!(matches!(error, ContentQueryError::InvalidPattern(_)));
    }

    #[tokio::test]
    async fn empty_query_is_rejected() {
        let error = ContentQuery::new("", false, false, false).expect_err("must reject");
        assert_eq!(error, ContentQueryError::EmptyQuery);
    }

    #[tokio::test]
    async fn whole_word_substring_search_rejects_a_match_inside_a_larger_word() {
        let content = b"cat concatenate cats\n".to_vec();
        let whole_word_query =
            ContentQuery::new("cat", false, false, true).expect("valid substring query");
        let outcome = search_content(
            content.as_slice(),
            &whole_word_query,
            100,
            &CancellationToken::new(),
        )
        .await
        .expect("search must succeed");
        assert_eq!(outcome.matches.len(), 1);
        assert_eq!(outcome.matches[0].match_start, 0);
    }

    #[tokio::test]
    async fn whole_word_regex_search_rejects_a_match_inside_a_larger_word() {
        let content = b"cat concatenate cats\n".to_vec();
        let whole_word_query =
            ContentQuery::new("cat", true, true, true).expect("valid regex query");
        let outcome = search_content(
            content.as_slice(),
            &whole_word_query,
            100,
            &CancellationToken::new(),
        )
        .await
        .expect("search must succeed");
        assert_eq!(outcome.matches.len(), 1);
        assert_eq!(outcome.matches[0].match_start, 0);
    }

    #[tokio::test]
    async fn search_stops_and_reports_truncation_at_max_matches() {
        let content = b"a\na\na\na\n".to_vec();
        let outcome = search_content(
            content.as_slice(),
            &query("a"),
            2,
            &CancellationToken::new(),
        )
        .await
        .expect("search must succeed");
        assert_eq!(outcome.matches.len(), 2);
        assert!(outcome.truncated);
    }

    #[tokio::test]
    async fn cancellation_stops_a_long_running_search() {
        let mut content = Vec::new();
        for _ in 0..(CANCELLATION_CHECK_INTERVAL_READS as usize + 2) {
            content.extend_from_slice(&vec![b'x'; READ_CHUNK_BYTES]);
            content.push(b'\n');
        }
        // The needle never appears, so `truncated` can never trigger the outer break first -
        // this isolates the cancellation-check path from the match-cap path.
        let cancellation = CancellationToken::new();
        cancellation.cancel();
        let result = search_content(
            content.as_slice(),
            &query("needle-not-present"),
            1_000_000,
            &cancellation,
        )
        .await;
        assert!(matches!(result, Err(VfsError::Cancelled)));
    }

    #[tokio::test]
    async fn a_pathologically_long_line_is_split_at_a_synthetic_boundary_without_oom() {
        let mut content = vec![b'y'; MAX_LINE_BYTES + 10];
        content.extend_from_slice(b"needle");
        content.push(b'\n');
        let outcome = search_content(
            content.as_slice(),
            &query("needle"),
            100,
            &CancellationToken::new(),
        )
        .await
        .expect("search must succeed");
        assert_eq!(outcome.matches.len(), 1);
        // The synthetic split does not advance line_number past the first real line.
        assert_eq!(outcome.matches[0].line_number, 1);
    }

    #[test]
    fn looks_like_binary_detects_a_nul_byte() {
        assert!(looks_like_binary(b"hello\0world"));
        assert!(!looks_like_binary(b"hello world"));
    }

    #[test]
    fn looks_like_binary_exempts_utf16_and_utf32_boms() {
        // "<?xml" encoded as UTF-16LE, as commonly produced by Windows tooling for .xml/.xsd.
        let utf16_le: Vec<u8> = "<?xml".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut sample = UTF16_LE_BOM.to_vec();
        sample.extend(utf16_le);
        assert!(!looks_like_binary(&sample));

        let utf16_be: Vec<u8> = "<?xml".encode_utf16().flat_map(u16::to_be_bytes).collect();
        let mut sample = UTF16_BE_BOM.to_vec();
        sample.extend(utf16_be);
        assert!(!looks_like_binary(&sample));

        let mut sample = UTF32_LE_BOM.to_vec();
        sample.extend([b'<', 0, 0, 0]);
        assert!(!looks_like_binary(&sample));

        let mut sample = UTF32_BE_BOM.to_vec();
        sample.extend([0, 0, 0, b'<']);
        assert!(!looks_like_binary(&sample));
    }

    #[test]
    fn looks_like_binary_exempts_utf16_without_a_bom() {
        let le: Vec<u8> = "Hello, world\r\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let be: Vec<u8> = "Hello, world\r\n"
            .encode_utf16()
            .flat_map(u16::to_be_bytes)
            .collect();
        assert!(!looks_like_binary(&le));
        assert!(!looks_like_binary(&be));
        // Scattered NULs are still binary, and so is a run of them.
        assert!(looks_like_binary(
            b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0\x03\0>\0"
        ));
        assert!(looks_like_binary(&[0_u8; 64]));
    }

    fn utf16(text: &str, big_endian: bool) -> Vec<u8> {
        text.encode_utf16()
            .flat_map(|unit| {
                if big_endian {
                    unit.to_be_bytes()
                } else {
                    unit.to_le_bytes()
                }
            })
            .collect()
    }

    #[tokio::test]
    async fn utf16_lines_are_split_and_matched_in_bytes_of_the_file() {
        for big_endian in [false, true] {
            let content = utf16("alpha\r\nbeta fox\nthe fox", big_endian);
            let outcome = search_content_in(
                content.as_slice(),
                &query("fox"),
                100,
                &CancellationToken::new(),
                if big_endian { UTF_16BE } else { UTF_16LE },
            )
            .await
            .expect("search must succeed");
            let starts: Vec<(u64, u64, u32)> = outcome
                .matches
                .iter()
                .map(|found| (found.line_number, found.match_start, found.match_len))
                .collect();
            // "alpha\r\n" is 14 bytes and "beta " 10 more; "beta fox\n" is 18 bytes and "the " 8.
            assert_eq!(
                starts,
                vec![(2, 24, 6), (3, 14 + 18 + 8, 6)],
                "big endian {big_endian}"
            );
        }
    }

    #[tokio::test]
    async fn a_surrogate_pair_counts_four_bytes_and_a_legacy_character_its_own_bytes() {
        let content = utf16("x\u{1F600}y", false);
        let outcome = search_content_in(
            content.as_slice(),
            &query("y"),
            10,
            &CancellationToken::new(),
            UTF_16LE,
        )
        .await
        .expect("search must succeed");
        assert_eq!(outcome.matches[0].match_start, 6);
        let (bytes, _, _) = encoding_rs::SHIFT_JIS.encode("日本語 テキスト\n二行目 日本語\n");
        let outcome = search_content_in(
            &*bytes,
            &query("日本"),
            10,
            &CancellationToken::new(),
            encoding_rs::SHIFT_JIS,
        )
        .await
        .expect("search must succeed");
        let found: Vec<(u64, u64, u32)> = outcome
            .matches
            .iter()
            .map(|found| (found.line_number, found.match_start, found.match_len))
            .collect();
        let second_line = (bytes.iter().position(|&b| b == b'\n').unwrap() + 1) as u64;
        assert_eq!(found, vec![(1, 0, 4), (2, second_line + 7, 4)]);
    }

    /// 2 GB of UTF-16 text generated on the fly: the offsets stay exact past `u32::MAX`.
    #[tokio::test]
    #[ignore = "streams 2 GB; run with --ignored"]
    async fn a_two_gigabyte_utf16_stream_reports_exact_offsets() {
        let line = utf16("0123456789 abcdef\n", false);
        let lines = 2_u64 * 1024 * 1024 * 1024 / line.len() as u64;
        let (mut writer, reader) = tokio::io::duplex(1 << 20);
        let feeder = tokio::spawn(async move {
            use tokio::io::AsyncWriteExt;
            let needle = utf16("needle\n", false);
            for _ in 0..lines {
                writer.write_all(&line).await.expect("write");
            }
            writer.write_all(&needle).await.expect("write");
        });
        let outcome = search_content_in(
            reader,
            &query("needle"),
            10,
            &CancellationToken::new(),
            UTF_16LE,
        )
        .await
        .expect("search must succeed");
        feeder.await.expect("feeder");
        assert_eq!(outcome.matches[0].match_start, lines * 36);
        assert_eq!(outcome.matches[0].match_len, 12);
    }
}
