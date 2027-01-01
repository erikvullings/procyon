//! Wire types for reading byte ranges from a single file and searching its
//! content (task 0088).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::location::LocationDto;

/// What to do when a `favicon` folder is there already.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum FaviconConflictDto {
    /// Write into it, replacing the icon files it holds.
    Replace,
    /// Make a second folder beside it.
    KeepBoth,
}

/// Draws a website icon set from a picture into a `favicon` folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateFaviconRequestDto {
    /// The SVG or raster picture.
    pub source: LocationDto,
    /// The folder the `favicon` folder goes into.
    pub folder: LocationDto,
    /// The name in the web manifest; empty when absent.
    pub app_name: Option<String>,
    /// Absent refuses when the folder exists.
    pub conflict: Option<FaviconConflictDto>,
}

/// What was written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateFaviconResponseDto {
    /// The folder holding the set.
    pub folder: LocationDto,
    /// The names of the files in it.
    pub files: Vec<String>,
    /// The `<link>` elements for a page's head.
    pub html: String,
}

/// Supplies a password for one archive to the current backend session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveCredentialRequestDto {
    /// Any location within the target archive; only the outer archive identity is cached.
    pub location: LocationDto,
    /// Password to cache in backend memory. Transport adapters must not log request bodies.
    #[schema(value_type = String, format = Password)]
    pub password: String,
    /// Also keep the password in the credential store (Keychain and the like), for this exact
    /// archive file. Off unless the person ticked "remember".
    #[serde(default)]
    pub remember: bool,
}

/// Asks the backend to use the password remembered for an archive, if there is one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RememberedArchivePasswordRequestDto {
    /// Any location within the target archive.
    pub location: LocationDto,
}

/// Whether a remembered password was found and handed to the archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RememberedArchivePasswordDto {
    /// `true` when the archive can now be opened without asking.
    pub applied: bool,
}

/// A nested archive with changes that are not yet written back to its containing archive.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveEditDto {
    /// Root of the nested archive; pass it back unchanged to resolve the edit.
    pub location: LocationDto,
    /// File name of the nested archive, for display.
    pub name: String,
}

/// Writes a nested archive's pending changes into its containing archive, or discards them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ResolveArchiveEditRequestDto {
    /// Root of the nested archive, as listed by [`ArchiveEditDto`].
    pub location: LocationDto,
    /// `true` replaces the archive inside its container; `false` throws the changes away.
    pub commit: bool,
}

/// Requests a byte range from a single file (`POST /api/v1/files/range`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(example = json!({
    "location": {"providerId": "local", "uri": "file:///Users/erik/report.txt"},
    "offset": 0,
    "length": 65536
}))]
pub struct ReadFileRangeRequestDto {
    /// The file to read from.
    pub location: LocationDto,
    /// The zero-based byte offset to start reading at.
    pub offset: u64,
    /// The number of bytes to read, capped server-side to a maximum chunk
    /// size; requesting more than remains in the file returns fewer bytes.
    pub length: u64,
}

/// One chunk of a file's content, starting at `offset`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(example = json!({
    "data": [72, 101, 108, 108, 111],
    "offset": 0,
    "length": 5,
    "eof": true,
    "probablyBinary": false
}))]
pub struct ReadFileRangeResponseDto {
    /// The chunk's raw bytes.
    pub data: Vec<u8>,
    /// The byte offset the chunk starts at (echoes the request).
    pub offset: u64,
    /// The number of bytes actually returned; may be less than requested if
    /// the file ends before `offset + length`.
    pub length: u64,
    /// Whether this chunk reached the end of the file.
    pub eof: bool,
    /// A NUL-byte sniff of the file's start, only populated when `offset`
    /// is `0`; `None` for later chunks of the same file.
    pub probably_binary: Option<bool>,
}

/// Loads one complete, bounded text file for editing (task 0099).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LoadEditableFileRequestDto {
    /// File to load.
    pub location: LocationDto,
    /// Decode the file in this WHATWG encoding instead of detecting one (task 0503).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoding: Option<String>,
}

/// A text file's line ending convention.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum TextLineEndingDto {
    /// `\n`.
    Lf,
    /// `\r\n`.
    Crlf,
    /// `\r`.
    Cr,
}

/// Complete text content (line endings normalised to `\n`) plus its optimistic revision token.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LoadEditableFileResponseDto {
    /// Editable text, decoded from `encoding`, with every line ending as `\n`.
    pub content: String,
    /// Opaque token representing the exact bytes loaded.
    pub revision: String,
    /// Exact byte length at load time.
    pub size: u64,
    /// The encoding the file was decoded in (a WHATWG label); send it back on save.
    pub encoding: String,
    /// The file's (dominant) line ending; send it back on save to keep it.
    pub line_ending: TextLineEndingDto,
    /// Whether the file starts with a byte order mark.
    pub byte_order_mark: bool,
    /// What the folder's `.editorconfig` files say about this file, when they say anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editor_config: Option<EditorConfigDto>,
}

/// How a line is indented.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum IndentStyleDto {
    /// Tab characters.
    Tab,
    /// Spaces.
    Space,
}

/// The `.editorconfig` properties the editor applies (task 0512). `charset` is already applied to
/// the load response's `encoding` and `byteOrderMark`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EditorConfigDto {
    /// `indent_style`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indent_style: Option<IndentStyleDto>,
    /// `indent_size`, in columns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indent_size: Option<u32>,
    /// `tab_width`, which follows `indent_size` when not set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab_width: Option<u32>,
    /// `end_of_line`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_of_line: Option<TextLineEndingDto>,
    /// `insert_final_newline`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insert_final_newline: Option<bool>,
    /// `trim_trailing_whitespace`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim_trailing_whitespace: Option<bool>,
    /// `charset`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charset: Option<String>,
}

/// Atomically replaces a text file after an optimistic revision check.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SaveEditableFileRequestDto {
    /// File to replace.
    pub location: LocationDto,
    /// Optional new destination used by explicit Save As conflict resolution.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination: Option<LocationDto>,
    /// New text content, with line endings as `\n`.
    pub content: String,
    /// Encode the content in this WHATWG encoding; UTF-8 when omitted (task 0503).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoding: Option<String>,
    /// Convert `\n` to this line ending when saving; left as `\n` when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_ending: Option<TextLineEndingDto>,
    /// Write a byte order mark first (UTF-8 and UTF-16 only).
    #[serde(default)]
    pub byte_order_mark: bool,
    /// Revision returned by the last load/save.
    pub expected_revision: String,
    /// Explicitly permits replacing content that changed since load.
    #[serde(default)]
    pub overwrite_conflict: bool,
}

/// Result of an atomic editable-file save.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SaveEditableFileResponseDto {
    /// Revision of the saved bytes.
    pub revision: String,
    /// Saved UTF-8 byte length.
    pub size: u64,
    /// Whether an explicit stale-content overwrite occurred.
    pub overwrote_conflict: bool,
}

/// A new file holding content the client already has (`POST /api/v1/files/create`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateFileWithContentRequestDto {
    /// The file to create; it must not exist.
    pub location: LocationDto,
    /// Its content, base64-encoded.
    pub data_base64: String,
}

/// Searches for a substring or regex within a single file's content
/// (`POST /api/v1/files/search`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(example = json!({
    "location": {"providerId": "local", "uri": "file:///Users/erik/report.txt"},
    "query": "error",
    "regex": false,
    "caseSensitive": false,
    "wholeWord": false
}))]
pub struct SearchInFileRequestDto {
    /// The file to search within.
    pub location: LocationDto,
    /// The substring or regex pattern to search for.
    pub query: String,
    /// Whether `query` is a regular expression rather than a plain substring.
    pub regex: bool,
    /// Whether the match is case-sensitive.
    pub case_sensitive: bool,
    /// Whether a match must be flanked by non-word characters (or line start/end), like an
    /// editor's "whole word" search toggle. Defaults to `false` for older clients that omit it.
    #[serde(default)]
    pub whole_word: bool,
    /// The file's text encoding as a WHATWG label (`utf-16le`, `shift_jis`, ...); UTF-8 when
    /// omitted. Offsets in the response are always bytes of the file (task 0503).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoding: Option<String>,
}

/// One match found by a [`SearchInFileRequestDto`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(example = json!({"lineNumber": 12, "offset": 34, "length": 5}))]
pub struct SearchInFileMatchDto {
    /// The one-based line number the match starts on.
    pub line_number: u64,
    /// The byte offset within the file the match starts at.
    pub offset: u64,
    /// The match's length in bytes.
    pub length: u32,
}

/// The result of a content search within a single file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(example = json!({"matches": [], "truncated": false}))]
pub struct SearchInFileResponseDto {
    /// Matches found, in file order, up to a server-side cap.
    pub matches: Vec<SearchInFileMatchDto>,
    /// Whether the result was cut off before scanning the whole file because
    /// the match cap was reached.
    pub truncated: bool,
}

/// Requested structured-data interpretation for a read-only viewer session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum StructuredViewFormatDto {
    /// Comma-separated or detected-delimiter records.
    Csv,
    /// Tab-separated records.
    Tsv,
    /// Arbitrary JSON shown as bounded highlighted text.
    Json,
    /// One JSON value per physical line.
    Ndjson,
    /// Excel workbook requiring bounded handling or external fallback.
    Excel,
}

/// Whether the first logical delimited record is presented as column labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum StructuredHeaderModeDto {
    /// Infer whether the first logical record is a header.
    Auto,
    /// Always use the first logical record as labels.
    FirstRow,
    /// Present the first logical record as data.
    None,
}

/// Renderer selected by the backend after applying bounded format checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum StructuredViewKindDto {
    /// Virtualized logical-record table.
    Table,
    /// Bounded raw JSON text with token spans.
    JsonText,
    /// In-app materialization would exceed the memory budget.
    ExternalFallback,
}

/// Opens a provider-neutral, read-only structured-data viewer session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OpenStructuredViewRequestDto {
    /// Provider-neutral source location.
    pub location: LocationDto,
    /// Requested structured-data interpretation.
    pub format: StructuredViewFormatDto,
    /// A one-character CSV/TSV delimiter override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delimiter: Option<String>,
    /// Initial header interpretation.
    #[serde(default = "default_header_mode")]
    pub header_mode: StructuredHeaderModeDto,
}

const fn default_header_mode() -> StructuredHeaderModeDto {
    StructuredHeaderModeDto::Auto
}

/// One bounded table row. No session response carries unbounded offset arrays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StructuredRowDto {
    /// Zero-based logical data-record index.
    pub index: u64,
    /// Decoded values for this one record only.
    pub cells: Vec<String>,
    /// Typed workbook metadata for non-empty cells. Empty for text formats.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cell_details: Vec<StructuredCellDto>,
}

/// Useful spreadsheet cell semantics without claiming formula recalculation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StructuredCellDto {
    /// Zero-based column index within the worksheet.
    pub column: u32,
    /// Displayed or cached value returned by the workbook.
    pub display: String,
    /// Stable value category for host renderers.
    pub value_type: StructuredCellValueTypeDto,
    /// Formula source, when the workbook reader exposes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formula: Option<String>,
}

/// Spreadsheet value categories preserved by the structured viewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum StructuredCellValueTypeDto {
    /// UTF-8 text.
    Text,
    /// Integer or floating-point number.
    Number,
    /// Boolean value.
    Boolean,
    /// Workbook cell error such as `#DIV/0!`.
    Error,
    /// Excel or ISO date/time value.
    DateTime,
    /// ISO duration value.
    Duration,
}

/// One worksheet tab and its bounded used dimensions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StructuredSheetDto {
    /// Worksheet tab label.
    pub name: String,
    /// Used row extent, including sparse gaps.
    pub row_count: u64,
    /// Used column extent, including sparse gaps.
    pub column_count: u32,
}

/// Initial session metadata and a bounded first page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OpenStructuredViewResponseDto {
    /// Opaque backend session identifier.
    pub session_id: Uuid,
    /// Safe renderer selected for the source.
    pub kind: StructuredViewKindDto,
    /// Revision recorded at session creation.
    pub source_revision: String,
    /// Source size at session creation.
    pub source_bytes: u64,
    /// Whether arbitrary bounded byte ranges are available.
    pub random_access: bool,
    /// Active one-byte table delimiter, when the session is tabular.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delimiter: Option<String>,
    /// Active header interpretation.
    pub header_mode: StructuredHeaderModeDto,
    /// Bounded column labels.
    pub headers: Vec<String>,
    /// Bounded initial logical-record page.
    pub rows: Vec<StructuredRowDto>,
    /// Workbook sheets in source order. Empty for non-workbook formats.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sheets: Vec<StructuredSheetDto>,
    /// Selected worksheet name for workbook sessions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_sheet: Option<String>,
    /// Bytes scanned by the incremental indexer.
    pub indexed_bytes: u64,
    /// Logical data records indexed so far.
    pub indexed_rows: u64,
    /// Exact logical-record total once EOF has been reached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_rows: Option<u64>,
    /// Whether the indexer reached EOF.
    pub indexing_complete: bool,
    /// Explicit provider or format limitation shown to the user (English fallback).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    /// Stable code of `warning` that clients localise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning_code: Option<String>,
    /// Raw diagnostic text the localised warning appends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning_detail: Option<String>,
}

/// Identifies a structured-view session for status or close operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StructuredViewSessionRequestDto {
    /// Opaque backend session identifier.
    pub session_id: Uuid,
}

/// Current bounded indexing progress for a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StructuredViewStatusDto {
    /// Bytes scanned by the incremental indexer.
    pub indexed_bytes: u64,
    /// Logical data records indexed so far.
    pub indexed_rows: u64,
    /// Exact logical-record total once EOF has been reached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_rows: Option<u64>,
    /// Whether the indexer reached EOF.
    pub indexing_complete: bool,
    /// Explicit provider or format limitation shown to the user (English fallback).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    /// Stable code of `warning` that clients localise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning_code: Option<String>,
    /// Raw diagnostic text the localised warning appends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning_detail: Option<String>,
}

/// Reads a bounded page of logical CSV/TSV/NDJSON records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReadStructuredRowsRequestDto {
    /// Opaque backend session identifier.
    pub session_id: Uuid,
    /// Zero-based first logical data record.
    pub start_row: u64,
    /// Bounded number of records requested.
    pub count: u16,
}

/// Bounded logical-record page plus current progress.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReadStructuredRowsResponseDto {
    /// Requested bounded logical-record page.
    pub rows: Vec<StructuredRowDto>,
    /// Logical records indexed so far.
    pub indexed_rows: u64,
    /// Exact logical-record total once EOF has been reached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_rows: Option<u64>,
    /// Whether the indexer reached EOF.
    pub indexing_complete: bool,
}

/// Changes table interpretation without reopening the source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStructuredViewRequestDto {
    /// Opaque backend session identifier.
    pub session_id: Uuid,
    /// Optional one-byte delimiter override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delimiter: Option<String>,
    /// Optional header interpretation override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header_mode: Option<StructuredHeaderModeDto>,
    /// Worksheet to select without reopening the workbook.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_sheet: Option<String>,
}

/// Reads a bounded raw JSON byte window and chunk-safe lexical token spans.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReadStructuredJsonWindowRequestDto {
    /// Opaque backend session identifier.
    pub session_id: Uuid,
    /// Requested source byte offset.
    pub offset: u64,
    /// Bounded maximum byte length.
    pub length: u32,
}

/// JSON lexical category used by the raw-window renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum JsonTokenKindDto {
    /// Object property string.
    Property,
    /// JSON string value or a chunk-spanning string segment.
    String,
    /// JSON number.
    Number,
    /// `true` or `false`.
    Boolean,
    /// `null`.
    Null,
    /// Container or separator punctuation.
    Punctuation,
    /// Byte not recognized by the incremental lexer.
    Invalid,
}

/// Byte-relative token span inside a JSON window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct JsonTokenSpanDto {
    /// Token category.
    pub kind: JsonTokenKindDto,
    /// Byte offset relative to the returned window.
    pub start: u32,
    /// Token length in bytes.
    pub length: u32,
}

/// Bounded raw JSON bytes and byte-relative lexical token spans.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReadStructuredJsonWindowResponseDto {
    /// UTF-8-boundary-aligned raw bytes.
    pub data: Vec<u8>,
    /// Actual source byte offset after UTF-8 alignment.
    pub offset: u64,
    /// Whether this window reaches EOF.
    pub eof: bool,
    /// Bounded token spans for `data`.
    pub tokens: Vec<JsonTokenSpanDto>,
}

/// Cursor-paged, cancellable table search. Sorting is deliberately absent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchStructuredRowsRequestDto {
    /// Opaque backend session identifier.
    pub session_id: Uuid,
    /// Case-insensitive substring query.
    pub query: String,
    /// Zero-based logical-record continuation cursor.
    #[serde(default)]
    pub cursor: u64,
    /// Maximum matches to return.
    pub limit: u16,
}

/// One bounded search page and an optional continuation cursor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchStructuredRowsResponseDto {
    /// Matching logical records.
    pub matches: Vec<StructuredRowDto>,
    /// Continuation row for the next bounded search page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<u64>,
    /// Whether the source indexer reached EOF.
    pub indexing_complete: bool,
}

/// Requests a directory's recursive total size (`POST /api/v1/directories/size`), for the Total
/// Commander-style "press a key on a folder to see how much space it consumes" behaviour
/// (task 0071).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(example = json!({
    "location": {"providerId": "local", "uri": "file:///Users/erik/Documents"}
}))]
pub struct CalculateFolderSizeRequestDto {
    /// The directory to sum.
    pub location: LocationDto,
}

/// The recursive total size of a directory and how many files were counted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(example = json!({"totalBytes": 104857600, "fileCount": 42}))]
pub struct CalculateFolderSizeResponseDto {
    /// Sum of every descendant file's (and unfollowed symlink's) size, in bytes.
    pub total_bytes: u64,
    /// Number of files (and symlinks) counted.
    pub file_count: u64,
    /// The part of `total_bytes` whose content is on this device. Cloud placeholders that are not
    /// downloaded contribute nothing; a local file contributes its full logical size, which can
    /// differ slightly from its allocated blocks (task 0164, phase 5).
    pub on_device_bytes: u64,
}

/// Requests an archive's recursively computed summary for the F3 viewer (task 0141).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveSummaryRequestDto {
    /// The outer local archive file; the application derives its `archive://...!/` root.
    pub location: LocationDto,
}

/// Content-derived archive format and provider-neutral recursive entry totals.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveSummaryResponseDto {
    /// Canonical format label derived by the archive provider from content.
    pub format: String,
    /// Number of file entries.
    pub file_count: u64,
    /// Number of directory entries.
    pub directory_count: u64,
    /// Sum of every file entry's uncompressed size.
    pub uncompressed_size: u64,
    /// Packed payload bytes when the format exposes them cheaply.
    pub compressed_size: Option<u64>,
}

/// One proposed rename of a batch: the entry and the name it should get (task 0524).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RenameItemDto {
    /// The entry to rename.
    pub location: LocationDto,
    /// Its proposed new name (a single file name, not a path).
    pub new_name: String,
}

/// Checks a batch rename before it runs (`POST /api/v1/files/rename/validate`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ValidateRenameBatchRequestDto {
    /// The renames, in the order the proposals are shown.
    pub items: Vec<RenameItemDto>,
}

/// Why one rename of a batch cannot run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum RenameProblemKindDto {
    /// The new name is empty.
    Empty,
    /// The new name is longer than 255 bytes.
    TooLong,
    /// The new name has a character the destination does not allow.
    ForbiddenCharacter,
    /// The new name is a reserved device name (Windows, SMB).
    ReservedName,
    /// The new name ends with a dot or a space (Windows, SMB).
    TrailingDotOrSpace,
    /// Another rename of the batch produces the same name.
    DuplicateTarget,
    /// An entry with that name exists and is not renamed away by the batch.
    AlreadyExists,
}

/// One rename that cannot run, by its position in the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RenameProblemDto {
    /// Position of the item in the request.
    pub index: usize,
    /// What is wrong.
    pub kind: RenameProblemKindDto,
}

/// The problems found; empty when the batch can run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ValidateRenameBatchResponseDto {
    /// Problems in item order.
    pub problems: Vec<RenameProblemDto>,
}

/// Asks which earlier copies of a file or folder the storage layer keeps (task 0534).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PreviousVersionsRequestDto {
    /// The file or folder whose earlier copies are wanted.
    pub location: LocationDto,
}

/// Where an earlier copy is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PreviousVersionSourceDto {
    /// A ZFS snapshot.
    Zfs,
    /// A snapper snapshot.
    Snapper,
    /// A Btrfs snapshot.
    Btrfs,
    /// A version the storage service keeps of the file (OneDrive, S3 object versions).
    Cloud,
    /// A macOS Time Machine backup.
    TimeMachine,
    /// A macOS local APFS snapshot.
    LocalSnapshot,
    /// A Windows volume shadow copy.
    ShadowCopy,
    /// A copy kept by Windows File History.
    FileHistory,
}

/// One earlier copy of a file or folder, readable at `location`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PreviousVersionDto {
    /// The mechanism that keeps the copy.
    pub source: PreviousVersionSourceDto,
    /// The snapshot's name or number.
    pub snapshot: String,
    /// When the snapshot was taken, when known.
    pub snapshot_time: Option<chrono::DateTime<chrono::Utc>>,
    /// Modification time of the copy.
    pub modified: Option<chrono::DateTime<chrono::Utc>>,
    /// Size in bytes (0 for a folder).
    pub size: u64,
    /// Whether the copy is a folder.
    pub is_directory: bool,
    /// Where the copy can be read (read-only). For a [`PreviousVersionSourceDto::Cloud`] version
    /// this is the file itself; the version is read through `version_id`.
    pub location: LocationDto,
    /// Names this version for restoring it or saving a copy: the service's own id for a
    /// [`PreviousVersionSourceDto::Cloud`] version, the URI of the copy for any other.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_id: Option<String>,
    /// Whether this is the version the file has now (a cloud history lists it first).
    #[serde(default)]
    pub current: bool,
    /// Who saved a cloud version, when the service says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified_by: Option<String>,
}

/// What a share link lets people do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ShareLinkKindDto {
    /// Read the item.
    View,
    /// Read and change the item.
    Edit,
}

/// Who may use a share link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ShareLinkScopeDto {
    /// Anyone in the account's organisation.
    Organization,
    /// Anyone who has the link; a tenant may forbid it.
    Anonymous,
}

/// Asks for a link that others can open a file or folder through (task 0507).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateShareLinkRequestDto {
    /// The file or folder to share.
    pub location: LocationDto,
    /// What the link allows.
    pub kind: ShareLinkKindDto,
    /// Who may use it.
    pub scope: ShareLinkScopeDto,
    /// When the link stops working; absent keeps it until revoked.
    #[serde(default)]
    pub expires_at: Option<chrono::DateTime<chrono::Utc>>,
}

/// A share link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ShareLinkDto {
    /// The address people open.
    pub url: String,
}

/// Picks one earlier version of a file, for restoring it or saving a copy of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PreviousVersionTargetDto {
    /// The file or folder whose history holds the version.
    pub location: LocationDto,
    /// The version, as `PreviousVersionDto::version_id` gave it.
    pub version_id: String,
}

/// Where a saved copy of a cloud version landed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SavedVersionCopyDto {
    /// The new file, beside the original.
    pub location: LocationDto,
}

/// The earlier copies found, newest snapshot first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PreviousVersionsResponseDto {
    /// The copies, newest first.
    pub versions: Vec<PreviousVersionDto>,
}

/// Opens a bounded, provider-neutral DOCX content-preview session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OpenDocxPreviewRequestDto {
    /// Provider-neutral DOCX source location.
    pub location: LocationDto,
}

/// One embedded image retained by a bounded DOCX preview session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DocxPreviewResourceDto {
    /// Opaque resource identifier scoped to the preview session.
    pub resource_id: Uuid,
    /// Package-relative source used by the generated semantic HTML.
    pub source: String,
    /// Browser media type for the bounded image bytes.
    pub media_type: String,
    /// Exact retained byte count.
    pub byte_length: u64,
}

/// Initial semantic DOCX content and bounded resource descriptors.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OpenDocxPreviewResponseDto {
    /// Opaque backend session identifier.
    pub session_id: Uuid,
    /// Revision recorded before parsing.
    pub source_revision: String,
    /// Source package bytes at session creation.
    pub source_bytes: u64,
    /// Semantic HTML fragment. Hosts must sanitize it before DOM insertion.
    pub html: String,
    /// Embedded images referenced by the HTML, fetched separately by id.
    pub resources: Vec<DocxPreviewResourceDto>,
    /// Word layout features deliberately omitted from this content view.
    pub omitted_features: Vec<String>,
}

/// Identifies a DOCX preview session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DocxPreviewSessionRequestDto {
    /// Opaque backend session identifier.
    pub session_id: Uuid,
}

/// Requests one bounded embedded DOCX resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReadDocxPreviewResourceRequestDto {
    /// Opaque backend session identifier.
    pub session_id: Uuid,
    /// Opaque resource identifier from the open response.
    pub resource_id: Uuid,
}

/// Embedded image bytes and their browser media type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReadDocxPreviewResourceResponseDto {
    /// Bounded raw image bytes.
    pub data: Vec<u8>,
    /// Browser media type for the bytes.
    pub media_type: String,
}

/// Opens a bounded, provider-neutral PowerPoint-to-PDF preview session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OpenPptxPreviewRequestDto {
    /// Provider-neutral PPTX source location.
    pub location: LocationDto,
}

/// Rendered PDF session metadata with an immediately displayable first slide.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OpenPptxPreviewResponseDto {
    /// Opaque backend session identifier.
    pub session_id: Uuid,
    /// Revision recorded before parsing.
    pub source_revision: String,
    /// Source package bytes at session creation.
    pub source_bytes: u64,
    /// Total slide count discovered during preflight, so the viewer can show the deck size
    /// (and a converting indicator) before the complete multi-page PDF finishes rendering.
    pub slide_count: usize,
    /// Bounded single-page PDF shown while the complete presentation renders.
    pub first_page_pdf: Vec<u8>,
}

/// Identifies a PPTX preview session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PptxPreviewSessionRequestDto {
    /// Opaque backend session identifier.
    pub session_id: Uuid,
}

/// Requests one bounded byte range from a rendered PowerPoint PDF.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReadPptxPreviewPdfRequestDto {
    /// Opaque backend session identifier.
    pub session_id: Uuid,
    /// Zero-based byte offset in the rendered PDF.
    pub offset: u64,
    /// Requested byte count, capped server-side.
    pub length: u64,
}

/// Requests a file's git commit history (`POST /api/v1/files/git-history`), for the Alt+Space
/// metadata panel's history section (task 0135).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(example = json!({
    "location": {"providerId": "local", "uri": "file:///Users/erik/report.txt"}
}))]
pub struct GetFileGitHistoryRequestDto {
    /// The file to look up history for.
    pub location: LocationDto,
}

/// One commit touching the requested file, newest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(example = json!({
    "commitId": "a1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0",
    "shortId": "a1b2c3d",
    "authorName": "Ada Lovelace",
    "authorEmail": "ada@example.com",
    "committedAt": "2026-01-15T09:30:00Z",
    "summary": "fix(app): handle empty selection"
}))]
pub struct GitLogEntryDto {
    /// The commit's full SHA.
    pub commit_id: String,
    /// The commit's abbreviated id, as `git log --oneline` would show it.
    pub short_id: String,
    /// The commit author's display name.
    pub author_name: String,
    /// The commit author's email address.
    pub author_email: String,
    /// When the commit was authored.
    pub committed_at: chrono::DateTime<chrono::Utc>,
    /// The commit message's first line.
    pub summary: String,
    /// The file's path in this commit, relative to the repository root.
    pub path: String,
    /// The path it had before, when this commit renamed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_path: Option<String>,
}

/// A file's git history: empty when the file is outside a git working tree, on a non-local
/// provider, or not yet tracked by any commit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(example = json!({"commits": []}))]
pub struct GetFileGitHistoryResponseDto {
    /// Commits touching the file, newest first, up to a server-side cap.
    pub commits: Vec<GitLogEntryDto>,
}

/// Requests the git state of the working tree that owns a folder
/// (`POST /api/v1/files/git-repository`), for the status bar's branch control (task 0331).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(example = json!({
    "location": {"providerId": "local", "uri": "file:///Users/erik/project"}
}))]
pub struct GetGitRepositoryRequestDto {
    /// A folder, or a file, inside the working tree.
    pub location: LocationDto,
}

/// The branches of a working tree and how far the current one is from its upstream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(example = json!({
    "branch": "main",
    "branches": ["feature-x", "main"],
    "ahead": 1,
    "behind": 0,
    "hasUpstream": true
}))]
pub struct GitRepositoryDto {
    /// The checked-out branch; absent on a detached head or before the first commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Local branch names, sorted.
    pub branches: Vec<String>,
    /// Commits ahead of the upstream, as of the last fetch (0 without an upstream).
    pub ahead: u32,
    /// Commits behind the upstream, as of the last fetch (0 without an upstream).
    pub behind: u32,
    /// Whether the current branch tracks an upstream branch.
    pub has_upstream: bool,
}

/// The git state for a folder: absent outside a git working tree and on non-local providers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(example = json!({"repository": null}))]
pub struct GetGitRepositoryResponseDto {
    /// The working tree's state, if the folder is inside one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<GitRepositoryDto>,
}

/// Switches a working tree to a local branch (`POST /api/v1/files/git-switch-branch`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(example = json!({
    "location": {"providerId": "local", "uri": "file:///Users/erik/project"},
    "branch": "feature-x"
}))]
pub struct SwitchGitBranchRequestDto {
    /// A folder, or a file, inside the working tree.
    pub location: LocationDto,
    /// The local branch to check out.
    pub branch: String,
}

/// The outcome of a branch switch. A refusal because local changes would be overwritten is a
/// normal outcome (`switched` false, `conflicts` listed), not an error.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(example = json!({"switched": false, "conflicts": ["src/main.rs"]}))]
pub struct SwitchGitBranchResponseDto {
    /// Whether the branch is now checked out.
    pub switched: bool,
    /// Paths whose local changes the switch would have overwritten, relative to the working tree.
    pub conflicts: Vec<String>,
}

impl From<fm_domain::GitLogEntry> for GitLogEntryDto {
    fn from(entry: fm_domain::GitLogEntry) -> Self {
        Self {
            commit_id: entry.commit_id,
            short_id: entry.short_id,
            author_name: entry.author_name,
            author_email: entry.author_email,
            committed_at: entry.committed_at,
            summary: entry.summary,
            path: entry.path,
            previous_path: entry.previous_path,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_location() -> LocationDto {
        LocationDto {
            provider_id: "local".to_owned(),
            uri: "file:///Users/erik/report.txt".to_owned(),
        }
    }

    #[test]
    fn read_file_range_request_round_trips_and_uses_camel_case_field_names() {
        let request = ReadFileRangeRequestDto {
            location: sample_location(),
            offset: 128,
            length: 65536,
        };
        let json = serde_json::to_string(&request).expect("serialization must succeed");
        assert!(json.contains("\"location\""));
        assert!(json.contains("\"offset\""));
        assert!(json.contains("\"length\""));
        let parsed: ReadFileRangeRequestDto =
            serde_json::from_str(&json).expect("deserialization must succeed");
        assert_eq!(request, parsed);
    }

    #[test]
    fn calculate_folder_size_request_round_trips_and_uses_camel_case_field_names() {
        let request = CalculateFolderSizeRequestDto {
            location: sample_location(),
        };
        let json = serde_json::to_string(&request).expect("serialization must succeed");
        assert!(json.contains("\"location\""));
        let parsed: CalculateFolderSizeRequestDto =
            serde_json::from_str(&json).expect("deserialization must succeed");
        assert_eq!(request, parsed);
    }

    #[test]
    fn calculate_folder_size_response_round_trips_and_uses_camel_case_field_names() {
        let response = CalculateFolderSizeResponseDto {
            total_bytes: 104_857_600,
            file_count: 42,
            on_device_bytes: 1_048_576,
        };
        let json = serde_json::to_string(&response).expect("serialization must succeed");
        assert!(json.contains("\"totalBytes\""));
        assert!(json.contains("\"fileCount\""));
        assert!(json.contains("\"onDeviceBytes\""));
        let parsed: CalculateFolderSizeResponseDto =
            serde_json::from_str(&json).expect("deserialization must succeed");
        assert_eq!(response, parsed);
    }

    #[test]
    fn archive_summary_response_round_trips_and_uses_camel_case_field_names() {
        let response = ArchiveSummaryResponseDto {
            format: "zip".to_owned(),
            file_count: 3,
            directory_count: 2,
            uncompressed_size: 4_096,
            compressed_size: Some(512),
        };
        let json = serde_json::to_string(&response).expect("serialization must succeed");
        assert!(json.contains("\"fileCount\""));
        assert!(json.contains("\"directoryCount\""));
        assert!(json.contains("\"uncompressedSize\""));
        assert!(json.contains("\"compressedSize\""));
        let parsed: ArchiveSummaryResponseDto =
            serde_json::from_str(&json).expect("deserialization must succeed");
        assert_eq!(response, parsed);
    }

    #[test]
    fn docx_preview_contract_round_trips_without_a_native_path_or_inline_image_bytes() {
        let session_id = Uuid::new_v4();
        let resource_id = Uuid::new_v4();
        let response = OpenDocxPreviewResponseDto {
            session_id,
            source_revision: "42:7".to_owned(),
            source_bytes: 42,
            html: r#"<p><img src="media/image1.png"></p>"#.to_owned(),
            resources: vec![DocxPreviewResourceDto {
                resource_id,
                source: "media/image1.png".to_owned(),
                media_type: "image/png".to_owned(),
                byte_length: 8,
            }],
            omitted_features: vec!["exact pagination".to_owned()],
        };

        let json = serde_json::to_value(&response).expect("serialize DOCX preview");
        assert_eq!(json["sessionId"], session_id.to_string());
        assert_eq!(json["resources"][0]["resourceId"], resource_id.to_string());
        assert!(json["resources"][0].get("data").is_none());
        assert!(json.get("path").is_none());
        let parsed: OpenDocxPreviewResponseDto =
            serde_json::from_value(json).expect("deserialize DOCX preview");
        assert_eq!(parsed, response);
    }

    #[test]
    fn read_file_range_response_round_trips_and_uses_camel_case_field_names() {
        let response = ReadFileRangeResponseDto {
            data: vec![72, 101, 108, 108, 111],
            offset: 0,
            length: 5,
            eof: true,
            probably_binary: Some(false),
        };
        let json = serde_json::to_string(&response).expect("serialization must succeed");
        assert!(json.contains("\"data\""));
        assert!(json.contains("\"eof\""));
        assert!(json.contains("\"probablyBinary\""));
        let parsed: ReadFileRangeResponseDto =
            serde_json::from_str(&json).expect("deserialization must succeed");
        assert_eq!(response, parsed);
    }

    #[test]
    fn read_file_range_response_serializes_data_as_a_plain_byte_array() {
        let response = ReadFileRangeResponseDto {
            data: vec![1, 2, 3],
            offset: 0,
            length: 3,
            eof: true,
            probably_binary: None,
        };
        let value = serde_json::to_value(&response).expect("serialization must succeed");
        assert_eq!(value["data"], serde_json::json!([1, 2, 3]));
        assert_eq!(value["probablyBinary"], serde_json::Value::Null);
    }

    #[test]
    fn search_in_file_request_round_trips_and_uses_camel_case_field_names() {
        let request = SearchInFileRequestDto {
            location: sample_location(),
            query: "error".to_owned(),
            regex: false,
            case_sensitive: false,
            whole_word: false,
            encoding: None,
        };
        let json = serde_json::to_string(&request).expect("serialization must succeed");
        assert!(json.contains("\"query\""));
        assert!(json.contains("\"regex\""));
        assert!(json.contains("\"caseSensitive\""));
        assert!(json.contains("\"wholeWord\""));
        let parsed: SearchInFileRequestDto =
            serde_json::from_str(&json).expect("deserialization must succeed");
        assert_eq!(request, parsed);
    }

    #[test]
    fn search_in_file_request_defaults_whole_word_to_false_when_omitted() {
        let json = serde_json::json!({
            "location": sample_location(),
            "query": "error",
            "regex": false,
            "caseSensitive": false,
        });
        let parsed: SearchInFileRequestDto =
            serde_json::from_value(json).expect("deserialization must succeed");
        assert!(!parsed.whole_word);
    }

    #[test]
    fn search_in_file_response_round_trips_and_uses_camel_case_field_names() {
        let response = SearchInFileResponseDto {
            matches: vec![SearchInFileMatchDto {
                line_number: 12,
                offset: 34,
                length: 5,
            }],
            truncated: false,
        };
        let json = serde_json::to_string(&response).expect("serialization must succeed");
        assert!(json.contains("\"lineNumber\""));
        assert!(json.contains("\"truncated\""));
        let parsed: SearchInFileResponseDto =
            serde_json::from_str(&json).expect("deserialization must succeed");
        assert_eq!(response, parsed);
    }

    #[test]
    fn get_file_git_history_request_round_trips_and_uses_camel_case_field_names() {
        let request = GetFileGitHistoryRequestDto {
            location: sample_location(),
        };
        let json = serde_json::to_string(&request).expect("serialization must succeed");
        assert!(json.contains("\"location\""));
        let parsed: GetFileGitHistoryRequestDto =
            serde_json::from_str(&json).expect("deserialization must succeed");
        assert_eq!(request, parsed);
    }

    #[test]
    fn get_file_git_history_response_round_trips_and_uses_camel_case_field_names() {
        let response = GetFileGitHistoryResponseDto {
            commits: vec![GitLogEntryDto {
                commit_id: "a1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0".to_owned(),
                short_id: "a1b2c3d".to_owned(),
                author_name: "Ada Lovelace".to_owned(),
                author_email: "ada@example.com".to_owned(),
                committed_at: "2026-01-15T09:30:00Z".parse().expect("valid timestamp"),
                summary: "fix(app): handle empty selection".to_owned(),
                path: "src/main.rs".to_owned(),
                previous_path: None,
            }],
        };
        let json = serde_json::to_string(&response).expect("serialization must succeed");
        assert!(json.contains("\"commitId\""));
        assert!(json.contains("\"shortId\""));
        assert!(json.contains("\"authorName\""));
        assert!(json.contains("\"authorEmail\""));
        assert!(json.contains("\"committedAt\""));
        let parsed: GetFileGitHistoryResponseDto =
            serde_json::from_str(&json).expect("deserialization must succeed");
        assert_eq!(response, parsed);
    }

    #[test]
    fn structured_view_open_request_round_trips_without_native_paths() {
        let request = OpenStructuredViewRequestDto {
            location: sample_location(),
            format: StructuredViewFormatDto::Csv,
            delimiter: Some(";".to_owned()),
            header_mode: StructuredHeaderModeDto::FirstRow,
        };

        let json = serde_json::to_value(&request).expect("serialization must succeed");
        assert_eq!(json["delimiter"], ";");
        assert_eq!(json["headerMode"], "firstRow");
        assert!(json.get("path").is_none());
        let parsed: OpenStructuredViewRequestDto =
            serde_json::from_value(json).expect("deserialization must succeed");
        assert_eq!(request, parsed);
    }
}
