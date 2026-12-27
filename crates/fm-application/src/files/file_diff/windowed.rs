//! The diff of files too large to send at once: a line index of both sides, their alignment, and
//! rows read back from the files a window at a time.

use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hasher};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Instant, SystemTime};

use fm_transport_dto::DiffRowDto;
use fm_vfs::{ProviderCapabilities, ProviderReadStream};
use similar::DiffOp;
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::align::align_hashes;
use super::{
    DIFF_DEADLINE, DiffOptions, Side, delete_row, equal_row, insert_row, line_key, replace_row,
};
use crate::error::ApplicationError;
use crate::files::file_editor::read_stream_error;
use crate::rejection::{Rejection, reason};

/// Most lines per side a windowed diff indexes (16 bytes each).
pub(super) const MAX_WINDOWED_LINES: usize = 30_000_000;
/// Longest stretch of one line sent to the view.
const MAX_ROW_CHARS: usize = 4096;
/// Indexes kept at once; the oldest is dropped, and its view asks again.
const MAX_SESSIONS: usize = 4;
/// Most lines (both sides) the kept indexes hold together; the newest is always kept.
const MAX_SESSION_LINES: usize = 2 * MAX_WINDOWED_LINES;
/// Longest line the indexer holds to hash it; a file with a longer one is not compared.
pub(super) const MAX_LINE_BYTES: usize = 8 * 1024 * 1024;
const READ_CHUNK: usize = 256 * 1024;

/// Where each line of one file starts, and the hash of what it is compared by.
struct LineIndex {
    /// Start of every line, then the end of the file.
    offsets: Vec<u64>,
    hashes: Vec<u64>,
}

struct IndexedSide {
    side: Side,
    offsets: Vec<u64>,
    modified: Option<SystemTime>,
}

pub(super) struct Session {
    left: IndexedSide,
    right: IndexedSide,
    options: DiffOptions,
    ops: Vec<DiffOp>,
    /// Row at which each operation begins.
    starts: Vec<usize>,
    pub(super) total_rows: u32,
    pub(super) change_starts: Vec<u32>,
    pub(super) change_lengths: Vec<u32>,
}

#[derive(Default)]
pub(super) struct Sessions(Mutex<VecDeque<(Uuid, Arc<Session>)>>);

impl Sessions {
    pub(super) fn insert(&self, session: Arc<Session>) -> Uuid {
        let id = Uuid::new_v4();
        let mut sessions = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        sessions.push_back((id, session));
        let lines = |session: &Session| session.left.offsets.len() + session.right.offsets.len();
        let mut held: usize = sessions.iter().map(|(_, session)| lines(session)).sum();
        while sessions.len() > 1 && (sessions.len() > MAX_SESSIONS || held > MAX_SESSION_LINES) {
            if let Some((_, oldest)) = sessions.pop_front() {
                held -= lines(&oldest);
            }
        }
        id
    }

    pub(super) fn get(&self, id: Uuid) -> Result<Arc<Session>, ApplicationError> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find(|(candidate, _)| *candidate == id)
            .map(|(_, session)| Arc::clone(session))
            .ok_or_else(|| {
                Rejection::new(
                    reason::DIFF_SESSION_EXPIRED,
                    "the comparison is no longer held; compare the files again",
                )
                .into()
            })
    }

    pub(super) fn remove(&self, id: Uuid) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(candidate, _)| *candidate != id);
    }
}

fn hash_line(line: &[u8], options: DiffOptions) -> u64 {
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    let mut hasher = DefaultHasher::new();
    if options.ignore_whitespace || options.ignore_case {
        hasher.write(line_key(&String::from_utf8_lossy(line), options).as_bytes());
    } else {
        hasher.write(line);
    }
    hasher.finish()
}

/// Indexes a stream; `None` when it has more than `max_lines` lines or a line over
/// [`MAX_LINE_BYTES`] that continues past a read. Lines are those of
/// `str::lines`: a final newline starts no further line.
async fn index_lines(
    mut reader: ProviderReadStream,
    options: DiffOptions,
    max_lines: usize,
) -> Result<Option<LineIndex>, ApplicationError> {
    let mut index = LineIndex {
        offsets: vec![0],
        hashes: Vec::new(),
    };
    let mut buffer = vec![0_u8; READ_CHUNK];
    // The start of a line that continues in the next chunk.
    let mut pending: Vec<u8> = Vec::new();
    // Offset of the first byte of `buffer`.
    let mut base = 0_u64;
    loop {
        let read = reader.read(&mut buffer).await.map_err(read_stream_error)?;
        if read == 0 {
            break;
        }
        let mut start = 0;
        while let Some(length) = buffer[start..read].iter().position(|&byte| byte == b'\n') {
            let line = &buffer[start..start + length];
            if pending.is_empty() {
                index.hashes.push(hash_line(line, options));
            } else {
                pending.extend_from_slice(line);
                index.hashes.push(hash_line(&pending, options));
                pending.clear();
            }
            start += length + 1;
            index.offsets.push(base + start as u64);
        }
        pending.extend_from_slice(&buffer[start..read]);
        base += read as u64;
        if index.hashes.len() > max_lines || pending.len() > MAX_LINE_BYTES {
            return Ok(None);
        }
    }
    if !pending.is_empty() {
        index.hashes.push(hash_line(&pending, options));
        index.offsets.push(base);
    }
    Ok((index.hashes.len() <= max_lines).then_some(index))
}

async fn modified_time(side: &Side, cancellation: &CancellationToken) -> Option<SystemTime> {
    let summary = side
        .provider
        .inspect(&side.entry, cancellation.clone())
        .await
        .ok()?;
    summary.modified_at.map(SystemTime::from)
}

/// Indexes and aligns both files; `None` when one of them has too many lines.
pub(super) async fn build(
    left: Side,
    right: Side,
    options: DiffOptions,
    cancellation: &CancellationToken,
) -> Result<Option<Session>, ApplicationError> {
    let mut indexed = Vec::with_capacity(2);
    for side in [left, right] {
        let modified = modified_time(&side, cancellation).await;
        let reader = super::open_stream(&side, cancellation).await?;
        let Some(index) = index_lines(reader, options, MAX_WINDOWED_LINES).await? else {
            return Ok(None);
        };
        indexed.push((side, modified, index));
    }
    let (Some(right), Some(left)) = (indexed.pop(), indexed.pop()) else {
        return Ok(None);
    };
    tokio::task::spawn_blocking(move || {
        let deadline = Instant::now() + DIFF_DEADLINE * 4;
        let ops = align_hashes(&left.2.hashes, &right.2.hashes, deadline);
        let indexed =
            |(side, modified, index): (Side, Option<SystemTime>, LineIndex)| IndexedSide {
                side,
                offsets: index.offsets,
                modified,
            };
        Ok(Some(session(indexed(left), indexed(right), options, ops)))
    })
    .await
    .map_err(super::task_failed)?
}

fn rows_of(op: &DiffOp) -> usize {
    op.old_range().len().max(op.new_range().len())
}

fn saturated(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn session(
    left: IndexedSide,
    right: IndexedSide,
    options: DiffOptions,
    ops: Vec<DiffOp>,
) -> Session {
    let mut starts = Vec::with_capacity(ops.len());
    let mut change_starts = Vec::new();
    let mut change_lengths = Vec::new();
    let mut row = 0;
    for op in &ops {
        starts.push(row);
        // A replacement pairs lines, so it is as long as its longer side.
        if !matches!(op, DiffOp::Equal { .. }) {
            change_starts.push(saturated(row));
            change_lengths.push(saturated(rows_of(op)));
        }
        row += rows_of(op);
    }
    Session {
        left,
        right,
        options,
        ops,
        starts,
        total_rows: saturated(row),
        change_starts,
        change_lengths,
    }
}

/// The lines `range` of one file, as they are shown.
async fn read_lines(
    indexed: &IndexedSide,
    range: std::ops::Range<usize>,
    cancellation: &CancellationToken,
) -> Result<Vec<String>, ApplicationError> {
    if range.is_empty() {
        return Ok(Vec::new());
    }
    let side = &indexed.side;
    let size = side
        .provider
        .file_size(&side.entry, cancellation.clone())
        .await?;
    if size != side.size || modified_time(side, cancellation).await != indexed.modified {
        return Err(Rejection::new(
            reason::DIFF_FILE_CHANGED,
            "a file changed while it was being compared",
        )
        .into());
    }
    let offset = indexed.offsets[range.start];
    let length = indexed.offsets[range.end] - offset;
    let random_access = side
        .provider
        .capabilities_for(&side.entry.location)?
        .contains(ProviderCapabilities::RANDOM_ACCESS);
    let mut reader = if random_access {
        side.provider
            .read_range(&side.entry, offset, Some(length), cancellation.clone())
            .await?
    } else {
        let mut reader = super::open_stream(side, cancellation).await?;
        crate::media::content_streaming::skip_bytes(&mut reader, offset)
            .await
            .map_err(read_stream_error)?;
        reader
    };
    let mut lines = Vec::with_capacity(range.len());
    // Line by line, keeping only the shown part, so one enormous line is not held whole.
    let mut buffer = vec![0_u8; READ_CHUNK];
    let (mut start, mut filled) = (0, 0);
    for line in range {
        let mut remaining = indexed.offsets[line + 1] - indexed.offsets[line];
        let mut bytes = Vec::new();
        while remaining > 0 {
            if start == filled {
                filled = reader.read(&mut buffer).await.map_err(read_stream_error)?;
                start = 0;
                if filled == 0 {
                    break;
                }
            }
            let take = usize::try_from(remaining)
                .unwrap_or(usize::MAX)
                .min(filled - start);
            // Four bytes hold any character.
            let room = (MAX_ROW_CHARS * 4 + 8).saturating_sub(bytes.len());
            bytes.extend_from_slice(&buffer[start..start + take.min(room)]);
            start += take;
            remaining -= take as u64;
        }
        lines.push(shown_text(&bytes));
    }
    Ok(lines)
}

fn shown_text(bytes: &[u8]) -> String {
    let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    let bytes = bytes.strip_suffix(b"\r").unwrap_or(bytes);
    let text = String::from_utf8_lossy(bytes);
    match text.char_indices().nth(MAX_ROW_CHARS) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.into_owned(),
    }
}

/// Rows `start..start + count` of the aligned files.
pub(super) async fn rows(
    session: &Session,
    start: u32,
    count: u32,
    cancellation: &CancellationToken,
) -> Result<Vec<DiffRowDto>, ApplicationError> {
    let start = start as usize;
    let end = start
        .saturating_add(count as usize)
        .min(session.total_rows as usize);
    // Per row: the operation's kind and the line of each side.
    let mut wanted = Vec::new();
    let mut at = session
        .starts
        .partition_point(|&first| first <= start)
        .saturating_sub(1);
    for row in start..end {
        while row >= session.starts[at] + rows_of(&session.ops[at]) {
            at += 1;
        }
        let op = &session.ops[at];
        let within = row - session.starts[at];
        let line =
            |range: std::ops::Range<usize>| (within < range.len()).then_some(range.start + within);
        wanted.push((
            matches!(op, DiffOp::Equal { .. }),
            line(op.old_range()),
            line(op.new_range()),
        ));
    }
    let span = |lines: &mut dyn Iterator<Item = usize>| {
        let first = lines.next();
        first.map_or(0..0, |first| first..lines.last().unwrap_or(first) + 1)
    };
    let left_span = span(&mut wanted.iter().filter_map(|row| row.1));
    let right_span = span(&mut wanted.iter().filter_map(|row| row.2));
    let left = read_lines(&session.left, left_span.clone(), cancellation).await?;
    let right = read_lines(&session.right, right_span.clone(), cancellation).await?;
    Ok(wanted
        .into_iter()
        .filter_map(|(equal, old, new)| {
            let old = old.map(|index| (index, left[index - left_span.start].as_str()));
            let new = new.map(|index| (index, right[index - right_span.start].as_str()));
            match (old, new) {
                (Some((i, a)), Some((j, b))) if equal => Some(equal_row(i, j, a, b)),
                (Some((i, a)), Some((j, b))) => Some(replace_row(i, j, a, b, session.options)),
                (Some((i, a)), None) => Some(delete_row(i, a)),
                (None, Some((j, b))) => Some(insert_row(j, b)),
                (None, None) => None,
            }
        })
        .collect())
}
