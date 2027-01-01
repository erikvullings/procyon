//! Transport types for notes (task 0337): plain Markdown files in one folder the person chooses,
//! searched semantically when that folder is indexed and by text otherwise. Notes are written
//! through the operation engine and the editor, or by the explicit actions of task 0531 (daily
//! note, quick capture, pasted images, rename with link updates).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{LocationDto, TerminalBlockDto};

/// Where notes live and what setup would suggest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NotesSetupDto {
    /// The configured notes folder; `None` until notes are set up.
    pub root: Option<LocationDto>,
    /// Whether the configured folder currently exists as a folder.
    pub root_exists: bool,
    /// The folder setup suggests on this host; `None` when the host guesses none (a server).
    pub suggested_root: Option<LocationDto>,
}

/// Checks or stores the notes folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SetNotesRootRequestDto {
    /// The folder. It must exist; setup creates it first through the operation engine.
    pub location: LocationDto,
}

/// Which search produced the hits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum NotesSearchStrategyDto {
    /// The semantic index of the notes folder.
    Semantic,
    /// A bounded text search over the notes folder.
    Text,
}

/// Searches the notes folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchNotesRequestDto {
    /// Workspace whose semantic consent applies; without one only the text search runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<Uuid>,
    /// What to look for.
    pub query: String,
    /// Most hits returned; the host caps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// One matching note.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoteHitDto {
    /// The note file.
    pub location: LocationDto,
    /// Its path inside the notes folder, with `/` separators.
    pub path: String,
    /// The front-matter title, the first heading, or the file name.
    pub title: String,
    /// Front-matter tags.
    pub tags: Vec<String>,
    /// The best matching line or passage, bounded.
    pub snippet: String,
    /// Relative rank within this result; higher is better.
    pub score: f32,
}

/// Ranked notes and how they were found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NotesSearchResultDto {
    /// The search that produced `hits`.
    pub strategy: NotesSearchStrategyDto,
    /// Best first.
    pub hits: Vec<NoteHitDto>,
}

/// Reads one note inside the notes folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReadNoteRequestDto {
    /// Path inside the notes folder, with `/` separators.
    pub path: String,
}

/// One note's text, with the revision the editor save expects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoteDto {
    /// The note file.
    pub location: LocationDto,
    /// Its path inside the notes folder.
    pub path: String,
    /// The whole file.
    pub content: String,
    /// Revision for `saveEditableFile`.
    pub revision: String,
}

/// Turns a terminal assistant session into a draft note (desktop host only, like the terminal).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftNoteRequestDto {
    /// The terminal tab's assistant session, whose conversation is included when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// Finished commands to include, oldest first.
    #[serde(default)]
    pub blocks: Vec<TerminalBlockDto>,
    /// Where the shell was working, as the location URI.
    pub working_directory: String,
    /// The shell's name when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
    /// The machine the shell ran on, for example an SSH host name; `None` for this computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// A title the person already typed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_hint: Option<String>,
}

/// A note proposed for review. Nothing is written until the person saves it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoteDraftDto {
    /// The note's title.
    pub title: String,
    /// Suggested file name inside the notes folder, ending in `.md`.
    pub file_name: String,
    /// Front-matter tags.
    pub tags: Vec<String>,
    /// The complete Markdown file, front matter included.
    pub content: String,
    /// How many values were replaced by a `[redacted…]` mark; the person should check them.
    pub redactions: u32,
}

/// A note the terminal assistant proposes to create or change (task 0337).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoteProposalDto {
    /// The existing note to replace, inside the notes folder; `None` for a new note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The proposed note, as a draft.
    pub draft: NoteDraftDto,
}

/// Where quick capture appends a line (task 0531).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum NotesCaptureTargetDto {
    /// The inbox note.
    Inbox,
    /// Today's note.
    Daily,
}

/// Daily note, quick capture and attachment settings (task 0531).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NotesPreferencesDto {
    /// Folder of daily notes, inside the notes folder.
    pub daily_folder: String,
    /// File name of a daily note: `YYYY`, `YY`, `MM`, `DD`.
    pub daily_format: String,
    /// Note new daily notes start from; empty for a plain title.
    pub daily_template: String,
    /// Folder for pasted images, next to the note.
    pub attachments_folder: String,
    /// Where quick capture appends.
    pub capture_target: NotesCaptureTargetDto,
    /// The inbox note.
    pub inbox_path: String,
    /// Desktop global shortcut for quick capture; empty turns it off.
    pub capture_shortcut: String,
}

/// Asks which notes link to a note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoteBacklinksRequestDto {
    /// The note.
    pub location: LocationDto,
}

/// One link to a note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoteBacklinkDto {
    /// The linking note.
    pub location: LocationDto,
    /// Its path inside the notes folder.
    pub path: String,
    /// Its title.
    pub title: String,
    /// The line holding the link.
    pub snippet: String,
    /// Zero-based line number.
    pub line: u32,
}

/// The notes that link to a note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoteBacklinksDto {
    /// The note's path; absent when the file is not a note in the notes folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Links to it, ordered by note.
    pub backlinks: Vec<NoteBacklinkDto>,
    /// Whether the notes folder holds more notes than were checked.
    pub truncated: bool,
}

/// A rename or move of one note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoteRenameRequestDto {
    /// The note.
    pub from: LocationDto,
    /// Its new location, inside the notes folder.
    pub to: LocationDto,
}

/// A line a rename changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoteLineChangeDto {
    /// Zero-based line number.
    pub line: u32,
    /// The line now.
    pub before: String,
    /// The line afterwards.
    pub after: String,
}

/// A note a rename rewrites.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoteRewriteDto {
    /// Its path before the rename.
    pub path: String,
    /// The lines that change.
    pub lines: Vec<NoteLineChangeDto>,
}

/// What a rename would change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoteRenamePreviewDto {
    /// The note's path now.
    pub from_path: String,
    /// Its path afterwards.
    pub to_path: String,
    /// Notes whose links are rewritten.
    pub changes: Vec<NoteRewriteDto>,
    /// Identifies exactly this preview.
    pub token: String,
}

/// Applies a previewed rename as one undoable operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ApplyNoteRenameRequestDto {
    /// The note.
    pub from: LocationDto,
    /// Its new location.
    pub to: LocationDto,
    /// The preview's token; refused when the notes changed since.
    pub token: String,
}

/// Opens or creates today's note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DailyNoteRequestDto {
    /// The person's local date, `YYYY-MM-DD`; the host's date without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
}

/// A line to add to the inbox or today's note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CaptureNoteRequestDto {
    /// The line.
    pub text: String,
    /// The person's local date, `YYYY-MM-DD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
}

/// A note that was opened, created or added to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoteTargetDto {
    /// The note.
    pub location: LocationDto,
    /// Its path inside the notes folder.
    pub path: String,
    /// Whether it was created now.
    pub created: bool,
}

/// An image pasted or dropped into a note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SaveNoteAttachmentRequestDto {
    /// The note.
    pub note: LocationDto,
    /// The image, base64-encoded.
    pub data_base64: String,
}

/// A saved attachment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoteAttachmentDto {
    /// The image file.
    pub location: LocationDto,
    /// The Markdown that shows it from the note.
    pub markdown: String,
}

/// One note in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoteListEntryDto {
    /// The note.
    pub location: LocationDto,
    /// Its path inside the notes folder.
    pub path: String,
    /// Milliseconds since the Unix epoch, when the folder's provider knows.
    pub modified_at: Option<i64>,
}

/// The notes in the notes folder, most recently changed first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoteListDto {
    /// At most 2000 notes.
    pub notes: Vec<NoteListEntryDto>,
    /// There are more notes than are listed.
    pub truncated: bool,
}
