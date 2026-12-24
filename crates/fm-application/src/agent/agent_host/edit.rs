//! The host's side of `edit_file`, `multi_edit` and `write_file` with `overwrite` (tasks 0352,
//! 0393): reads the file inside the working folder, applies the edits (or the new text) in memory,
//! and shows the person a diff. The file is written only after they
//! approve (or in auto-approve mode), and only when it has not changed since the diff was made.
//!
//! Writes go through the VFS provider like `write_file`'s, so a local and an SSH folder behave the
//! same. An edit is not an operation-engine job: like `write_file` it is one bounded write of a
//! text file the person approved, and the diff they saw is its record.

use fm_domain::{EntryId, Location};
use fm_vfs::{EntryRef, ProviderRegistry, RemoveOptions, WriteOptions};
use sendril_agent::edit::{EditMatch, EditRequest, MAX_EDITED_FILE_BYTES, try_edits};
use sendril_agent::{CallOutcome, FileChange, fingerprint};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio_util::sync::CancellationToken;

use super::{ToolHost, is_document};

/// An edit worked out and waiting for the person, with what it was made from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingEdit {
    /// The path as the model named it.
    pub(crate) path: String,
    location: Location,
    after: String,
    /// How the edits matched; `None` when the whole text was replaced.
    tier: Option<EditMatch>,
    edits: usize,
    /// What the person is shown, and what the host reports once it is written. Its `before`
    /// fingerprint is what the edit was made from.
    pub(crate) change: FileChange,
}

/// Why an edit could not be worked out: the text for the model, and how the host classifies it
/// (task 0412).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PrepareError {
    /// How the call is reported.
    pub(crate) outcome: CallOutcome,
    /// The text for the model.
    pub(crate) message: String,
}

impl PrepareError {
    fn failed(message: impl Into<String>) -> Self {
        Self {
            outcome: CallOutcome::Failed,
            message: message.into(),
        }
    }
}

impl From<sendril_agent::edit::EditsError> for PrepareError {
    fn from(error: sendril_agent::edit::EditsError) -> Self {
        Self {
            outcome: error.outcome(),
            message: error.to_string(),
        }
    }
}

impl From<String> for PrepareError {
    fn from(message: String) -> Self {
        Self::failed(message)
    }
}

impl PendingEdit {
    /// How the edits matched; `None` when the whole text was replaced.
    pub(crate) fn tier(&self) -> Option<EditMatch> {
        self.tier
    }

    /// The line for the person once it is written.
    pub(crate) fn step(&self) -> String {
        format!(
            "Edited {} (+{} −{})",
            self.path, self.change.added, self.change.removed
        )
    }

    /// The text for the model once it is written.
    pub(crate) fn result(&self) -> String {
        match self.tier {
            Some(tier) if self.edits > 1 => format!(
                "Edited {} with {} edits: {} line(s) added, {} removed (matched {tier}).",
                self.path, self.edits, self.change.added, self.change.removed
            ),
            Some(tier) => format!(
                "Edited {}: {} line(s) added, {} removed (matched {tier}).",
                self.path, self.change.added, self.change.removed
            ),
            None => format!(
                "Replaced the text of {}: {} line(s) added, {} removed.",
                self.path, self.change.added, self.change.removed
            ),
        }
    }
}

/// What changes in the file.
#[derive(Debug, Clone, Copy)]
pub(crate) enum NewText<'a> {
    /// Replacements, applied in order, all or none.
    Edits(&'a [EditRequest]),
    /// The whole new text.
    Whole(&'a str),
}

/// Works out the change to `path` against the file as it is now. The error is the text for the
/// model.
pub(crate) async fn prepare(
    host: Option<&ToolHost>,
    providers: &ProviderRegistry,
    path: &str,
    new: NewText<'_>,
) -> Result<PendingEdit, PrepareError> {
    if is_document(path) {
        return Err(PrepareError::failed(format!(
            "{path} is a document the assistant reads by conversion; it cannot be edited."
        )));
    }
    let host = host.ok_or_else(|| PrepareError::failed("the working folder cannot be reached."))?;
    let location = host
        .document_location(providers, path)
        .await
        .map_err(|error| PrepareError::failed(error.to_string()))?;
    let before = read_text(providers, &location, path).await?;
    let (after, tier, edits) = match new {
        NewText::Edits(edits) => {
            let (after, tier) = try_edits(&before, edits)?;
            (after, Some(tier), edits.len())
        }
        NewText::Whole(text) if text == before => {
            return Err(PrepareError::failed(format!(
                "{path} already has exactly this text."
            )));
        }
        NewText::Whole(text) => (text.to_owned(), None, 0),
    };
    let change = FileChange::between(path, Some(&before), &after);
    Ok(PendingEdit {
        path: path.to_owned(),
        location,
        after,
        tier,
        edits,
        change,
    })
}

/// Writes an approved edit, unless the file changed since it was worked out.
pub(crate) async fn apply(providers: &ProviderRegistry, edit: &PendingEdit) -> Result<(), String> {
    let now = read_text(providers, &edit.location, &edit.path).await?;
    if Some(fingerprint(&now)) != edit.change.before {
        return Err(format!(
            "{} changed after the edit was proposed, so it was not written. Read it again.",
            edit.path
        ));
    }
    let failed = || format!("{} could not be written.", edit.path);
    let provider = providers.resolve(&edit.location).map_err(|_| failed())?;
    let mut stream = provider
        .open_write(
            &edit.location,
            WriteOptions {
                overwrite: true,
                ..Default::default()
            },
            CancellationToken::new(),
        )
        .await
        .map_err(|_| failed())?;
    stream
        .write_all(edit.after.as_bytes())
        .await
        .map_err(|_| failed())?;
    stream.shutdown().await.map_err(|_| failed())
}

/// Removes a file, unless it changed since `change` was worked out (the text the person saw).
pub(crate) async fn remove(
    providers: &ProviderRegistry,
    location: &Location,
    path: &str,
    change: &FileChange,
) -> Result<(), String> {
    let now = read_text(providers, location, path).await?;
    if Some(fingerprint(&now)) != change.before {
        return Err(format!(
            "{path} changed after the deletion was proposed, so it was not deleted. Read it again."
        ));
    }
    let failed = || format!("{path} could not be deleted.");
    let provider = providers.resolve(location).map_err(|_| failed())?;
    let entry = EntryRef {
        id: EntryId::new(),
        location: location.clone(),
    };
    provider
        .remove(&entry, RemoveOptions::default(), CancellationToken::new())
        .await
        .map_err(|_| failed())
}

/// The file's text, refused when it is too large or not UTF-8.
pub(super) async fn read_text(
    providers: &ProviderRegistry,
    location: &Location,
    path: &str,
) -> Result<String, String> {
    let unreadable = || format!("{path} cannot be read.");
    let provider = providers.resolve(location).map_err(|_| unreadable())?;
    let entry = EntryRef {
        id: EntryId::new(),
        location: location.clone(),
    };
    let reader = provider
        .open_read(&entry, CancellationToken::new())
        .await
        .map_err(|_| unreadable())?;
    let mut bytes = Vec::new();
    reader
        .take(MAX_EDITED_FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|_| unreadable())?;
    if bytes.len() > MAX_EDITED_FILE_BYTES {
        return Err(format!(
            "{path} is larger than {} KiB and is not edited.",
            MAX_EDITED_FILE_BYTES / 1024
        ));
    }
    String::from_utf8(bytes).map_err(|_| format!("{path} is not a text file."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(old: &str) -> EditRequest {
        EditRequest {
            path: "a.txt".to_owned(),
            old_text: old.to_owned(),
            new_text: "x".to_owned(),
            replace_all: false,
        }
    }

    #[test]
    fn a_text_that_is_not_there_and_one_that_is_everywhere_are_classified() {
        let missing = try_edits("alpha", &[request("beta")]).unwrap_err();
        assert_eq!(
            PrepareError::from(missing).outcome,
            CallOutcome::EditNoMatch
        );
        let twice = try_edits("ab ab", &[request("ab")]).unwrap_err();
        let twice = PrepareError::from(twice);
        assert_eq!(twice.outcome, CallOutcome::EditAmbiguous);
        assert!(twice.message.contains("occurs 2 times"));
    }

    #[test]
    fn a_failing_edit_of_several_names_its_position() {
        let error =
            try_edits("one", &[request("one"), request("three")]).map_err(PrepareError::from);
        assert!(error.unwrap_err().message.starts_with("edit 2 of 2:"));
    }
}
