//! The writes of task 0531: today's note, quick capture and pasted images. Each is an explicit
//! action of the person. Everything is written to a temporary sibling and published in one step,
//! a new file never replaces an existing one, a line is only appended to the note as it was just
//! read, and nothing is written through a link or outside the notes folder.

use chrono::{DateTime, NaiveDate, TimeZone};
use fm_domain::{EntryId, Location};
use fm_settings::{NotesCaptureTarget, NotesPreferences};
use fm_vfs::{CopyCommitOptions, EntryRef, VfsError, WriteOptions};
use tokio::io::AsyncWriteExt as _;
use tokio_util::sync::CancellationToken;

use super::format::slugify;
use super::rename::content_hash;
use super::store::{MAX_NOTE_BYTES, NotesError, NotesStore, is_note_name, is_portable_name};
use crate::files::file_editor::touch;

/// Largest image attached.
pub(crate) const MAX_ATTACHMENT_BYTES: usize = 10 * 1024 * 1024;
/// Longest captured line, in characters.
const MAX_CAPTURE_CHARS: usize = 2000;
/// Names tried for an attachment before giving up.
const MAX_ATTACHMENT_SUFFIX: u32 = 100;
/// Times a capture is retried when the note changes under it.
const CAPTURE_ATTEMPTS: u32 = 3;

/// A note that was opened, created or added to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NoteTarget {
    pub(crate) location: Location,
    pub(crate) path: String,
    pub(crate) created: bool,
}

/// The preferences, cleaned, or why they cannot be used.
pub(crate) fn validate_preferences(
    preferences: NotesPreferences,
) -> Result<NotesPreferences, NotesError> {
    let daily_folder = folder_parts(&preferences.daily_folder)?.join("/");
    let attachments = folder_parts(&preferences.attachments_folder)?;
    let daily_format = preferences.daily_format.trim().to_owned();
    let sample = NaiveDate::from_ymd_opt(2026, 12, 31)
        .map(|date| daily_file_name(&daily_format, date))
        .unwrap_or_default();
    if daily_format.is_empty() || !is_portable_name(&sample) {
        return Err(NotesError::InvalidName(daily_format));
    }
    let daily_template = note_path(&preferences.daily_template, true)?;
    let inbox_path = note_path(&preferences.inbox_path, false)?;
    Ok(NotesPreferences {
        daily_folder,
        daily_format,
        daily_template,
        attachments_folder: attachments.join("/"),
        inbox_path,
        capture_shortcut: preferences.capture_shortcut.trim().to_owned(),
        capture_target: preferences.capture_target,
    })
}

/// The segments of a folder inside the notes folder; `..`, hidden and unportable names are
/// refused.
fn folder_parts(folder: &str) -> Result<Vec<String>, NotesError> {
    let parts: Vec<String> = folder
        .trim()
        .split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != ".")
        .map(str::to_owned)
        .collect();
    if folder.trim().starts_with(['/', '\\']) || !parts.iter().all(|part| is_portable_name(part)) {
        return Err(NotesError::InvalidName(folder.to_owned()));
    }
    Ok(parts)
}

fn note_path(path: &str, optional: bool) -> Result<String, NotesError> {
    let parts = folder_parts(path)?;
    match parts.last() {
        None if optional => Ok(String::new()),
        Some(name) if is_note_name(name) => Ok(parts.join("/")),
        _ => Err(NotesError::InvalidName(path.to_owned())),
    }
}

/// `format` with `YYYY`, `YY`, `MM` and `DD` replaced, as a Markdown file name.
pub(crate) fn daily_file_name(format: &str, date: NaiveDate) -> String {
    let stem = format
        .replace("YYYY", &date.format("%Y").to_string())
        .replace("YY", &date.format("%y").to_string())
        .replace("MM", &date.format("%m").to_string())
        .replace("DD", &date.format("%d").to_string());
    format!("{stem}.md")
}

/// Opens today's note, creating it from the template when it is missing.
pub(crate) async fn daily_note(
    store: &NotesStore,
    preferences: &NotesPreferences,
    date: NaiveDate,
    time: &str,
) -> Result<NoteTarget, NotesError> {
    let preferences = validate_preferences(preferences.clone())?;
    let name = daily_file_name(&preferences.daily_format, date);
    let folders = folder_parts(&preferences.daily_folder)?;
    let folders: Vec<&str> = folders.iter().map(String::as_str).collect();
    let folder = store.ensure_folder(store.root(), &folders).await?;
    let path = [folders.as_slice(), &[name.as_str()]].concat().join("/");
    let location = folder
        .join(&name)
        .map_err(|_| NotesError::InvalidName(name.clone()))?;
    let existing = NoteTarget {
        location: location.clone(),
        path: path.clone(),
        created: false,
    };
    if store.exists(&location).await {
        // A link or a folder of that name is refused rather than opened.
        store.locate(&path).await?;
        return Ok(existing);
    }
    let title = name.trim_end_matches(".md");
    let day = date.format("%Y-%m-%d").to_string();
    let content = if preferences.daily_template.is_empty() {
        format!("# {title}\n\n")
    } else {
        store
            .read(&preferences.daily_template)
            .await?
            .text
            .replace("{{date}}", &day)
            .replace("{{time}}", time)
            .replace("{{title}}", title)
    };
    match create_file(store, &folder, &location, content.as_bytes()).await {
        Ok(()) => Ok(NoteTarget {
            created: true,
            ..existing
        }),
        Err(NotesError::Exists(_)) => Ok(existing),
        Err(error) => Err(error),
    }
}

/// Appends `- text` to the inbox or today's note.
pub(crate) async fn capture(
    store: &NotesStore,
    preferences: &NotesPreferences,
    date: NaiveDate,
    time: &str,
    text: &str,
) -> Result<NoteTarget, NotesError> {
    let line: String = text
        .split(['\n', '\r'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_CAPTURE_CHARS)
        .collect();
    if line.is_empty() {
        return Err(NotesError::Empty);
    }
    let preferences = validate_preferences(preferences.clone())?;
    let target = match preferences.capture_target {
        NotesCaptureTarget::Daily => daily_note(store, &preferences, date, time).await?,
        NotesCaptureTarget::Inbox => inbox(store, &preferences.inbox_path).await?,
    };
    for _ in 0..CAPTURE_ATTEMPTS {
        let current = store.read(&target.path).await?.text;
        let newline = if current.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let separator = if current.is_empty() || current.ends_with('\n') {
            ""
        } else {
            newline
        };
        let updated = format!("{current}{separator}- {line}{newline}");
        if updated.len() as u64 > MAX_NOTE_BYTES {
            return Err(NotesError::NotText(target.path));
        }
        match replace_file(
            store,
            &target.location,
            content_hash(current.as_bytes()),
            updated.as_bytes(),
        )
        .await
        {
            Ok(()) => return Ok(target),
            Err(NotesError::Changed) => {}
            Err(error) => return Err(error),
        }
    }
    Err(NotesError::Changed)
}

async fn inbox(store: &NotesStore, path: &str) -> Result<NoteTarget, NotesError> {
    let parts = folder_parts(path)?;
    let (name, folders) = parts
        .split_last()
        .ok_or_else(|| NotesError::InvalidName(path.to_owned()))?;
    let folders: Vec<&str> = folders.iter().map(String::as_str).collect();
    let folder = store.ensure_folder(store.root(), &folders).await?;
    let location = folder
        .join(name)
        .map_err(|_| NotesError::InvalidName(name.clone()))?;
    let mut created = false;
    if !store.exists(&location).await {
        match create_file(store, &folder, &location, b"# Inbox\n\n").await {
            Ok(()) => created = true,
            Err(NotesError::Exists(_)) => {}
            Err(error) => return Err(error),
        }
    }
    let location = store.locate(path).await?;
    Ok(NoteTarget {
        location,
        path: path.to_owned(),
        created,
    })
}

/// The extension of a supported image, from its first bytes. SVG is not one: it can carry script.
fn image_extension(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("gif")
    } else if bytes.len() > 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

/// Saves a pasted image in the attachments folder beside the note and returns where it went and
/// the Markdown that shows it.
pub(crate) async fn save_attachment<Tz: TimeZone>(
    store: &NotesStore,
    preferences: &NotesPreferences,
    note: &Location,
    bytes: &[u8],
    now: DateTime<Tz>,
) -> Result<(Location, String), NotesError>
where
    Tz::Offset: std::fmt::Display,
{
    let extension = image_extension(bytes)
        .filter(|_| bytes.len() <= MAX_ATTACHMENT_BYTES)
        .ok_or(NotesError::InvalidImage)?;
    let path = store
        .path_of(note)
        .await
        .ok_or_else(|| NotesError::NotAvailable(note.name().unwrap_or_default()))?;
    let folders = folder_parts(&preferences.attachments_folder)?;
    let folders: Vec<&str> = folders.iter().map(String::as_str).collect();
    let note = store.locate(&path).await?;
    let parent = note
        .parent()
        .ok()
        .flatten()
        .ok_or_else(|| NotesError::NotAvailable(path.clone()))?;
    let folder = store.ensure_folder(&parent, &folders).await?;
    let name = path.rsplit('/').next().unwrap_or(&path);
    let stem = slugify(name.rsplit_once('.').map_or(name, |(stem, _)| stem));
    let stamp = now.format("%Y%m%d-%H%M%S").to_string();
    for suffix in 1..=MAX_ATTACHMENT_SUFFIX {
        let file = if suffix == 1 {
            format!("{stem}-{stamp}.{extension}")
        } else {
            format!("{stem}-{stamp}-{suffix}.{extension}")
        };
        let location = folder
            .join(&file)
            .map_err(|_| NotesError::InvalidName(file.clone()))?;
        match create_file(store, &folder, &location, bytes).await {
            Ok(()) => {
                let link: String = folders
                    .iter()
                    .map(|part| {
                        percent_encoding::utf8_percent_encode(
                            part,
                            percent_encoding::NON_ALPHANUMERIC,
                        )
                        .to_string()
                        .replace("%2D", "-")
                        .replace("%5F", "_")
                    })
                    .chain([file])
                    .collect::<Vec<_>>()
                    .join("/");
                return Ok((location, format!("![]({link})")));
            }
            Err(NotesError::Exists(_)) => {}
            Err(error) => return Err(error),
        }
    }
    Err(NotesError::Exists(stem))
}

/// Creates a file that must not exist yet.
pub(crate) async fn create_file(
    store: &NotesStore,
    folder: &Location,
    location: &Location,
    bytes: &[u8],
) -> Result<(), NotesError> {
    publish(store, folder, location, None, bytes).await
}

/// Replaces a note, only while it still holds the text with `expected` hash.
pub(crate) async fn replace_file(
    store: &NotesStore,
    location: &Location,
    expected: [u8; 32],
    bytes: &[u8],
) -> Result<(), NotesError> {
    let folder = location
        .parent()
        .ok()
        .flatten()
        .ok_or_else(|| NotesError::WriteFailed(location.name().unwrap_or_default()))?;
    publish(store, &folder, location, Some(expected), bytes).await
}

async fn publish(
    store: &NotesStore,
    folder: &Location,
    location: &Location,
    replacing: Option<[u8; 32]>,
    bytes: &[u8],
) -> Result<(), NotesError> {
    let shown = location.name().unwrap_or_default();
    let failed = || NotesError::WriteFailed(shown.clone());
    let provider = store.provider();
    let temporary = folder
        .join(&format!(".fm-note-{}.tmp", uuid::Uuid::new_v4()))
        .map_err(|_| failed())?;
    let result = async {
        let mut writer = provider
            .open_write(
                &temporary,
                WriteOptions::default(),
                CancellationToken::new(),
            )
            .await
            .map_err(|_| failed())?;
        writer.write_all(bytes).await.map_err(|_| failed())?;
        writer.shutdown().await.map_err(|_| failed())?;
        drop(writer);
        // Read again as late as possible, so a change made meanwhile is not lost.
        if let Some(expected) = replacing {
            let current = store.read_text(location, MAX_NOTE_BYTES, &shown).await?;
            if content_hash(current.as_bytes()) != expected {
                return Err(NotesError::Changed);
            }
        }
        let source = EntryRef {
            id: EntryId::new(),
            location: if replacing.is_some() {
                location.clone()
            } else {
                temporary.clone()
            },
        };
        provider
            .commit_copy(
                &source,
                &temporary,
                location,
                CopyCommitOptions {
                    overwrite: replacing.is_some(),
                    // A replaced note keeps its permissions; a new one has nothing to keep.
                    preserve_metadata: replacing.is_some(),
                },
                CancellationToken::new(),
            )
            .await
            .map_err(|error| match error {
                VfsError::AlreadyExists { .. } => NotesError::Exists(shown.clone()),
                _ => failed(),
            })?;
        if replacing.is_some() {
            touch(store.provider(), location).await;
        }
        Ok(())
    }
    .await;
    if result.is_err() {
        let _ = provider
            .discard_copy(&temporary, CancellationToken::new())
            .await;
    }
    result
}

#[cfg(test)]
mod tests;
