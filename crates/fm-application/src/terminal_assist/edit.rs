//! The terminal host's side of `edit_file` (task 0352): reads the file inside the working folder,
//! applies the edit in memory, and shows the person a diff. The file is written only after they
//! approve (or in auto-approve mode), and only when it has not changed since the diff was made.
//!
//! Writes go through the VFS provider like `write_file`'s, so a local and an SSH folder behave the
//! same. An edit is not an operation-engine job: like `write_file` it is one bounded write of a
//! text file the person approved, and the diff they saw is its record.

use fm_agent::{
    EditMatch, EditRequest, FileChange, MAX_EDITED_FILE_BYTES, fingerprint, match_edit,
};
use fm_domain::{EntryId, Location};
use fm_vfs::{EntryRef, ProviderRegistry, WriteOptions};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio_util::sync::CancellationToken;

use crate::agent_host::{ToolHost, is_document};

/// An edit worked out and waiting for the person, with what it was made from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingEdit {
    /// The path as the model named it.
    pub(crate) path: String,
    location: Location,
    after: String,
    tier: EditMatch,
    /// What the person is shown, and what the host reports once it is written. Its `before`
    /// fingerprint is what the edit was made from.
    pub(crate) change: FileChange,
}

impl PendingEdit {
    /// The line for the person once it is written.
    pub(crate) fn step(&self) -> String {
        format!(
            "Edited {} (+{} −{})",
            self.path, self.change.added, self.change.removed
        )
    }

    /// The text for the model once it is written.
    pub(crate) fn result(&self) -> String {
        format!(
            "Edited {}: {} line(s) added, {} removed (matched {}).",
            self.path, self.change.added, self.change.removed, self.tier
        )
    }
}

/// Works out `request` against the file as it is now. The error is the text for the model.
pub(crate) async fn prepare(
    host: Option<&ToolHost>,
    providers: &ProviderRegistry,
    request: &EditRequest,
) -> Result<PendingEdit, String> {
    let path = request.path.as_str();
    if is_document(path) {
        return Err(format!(
            "{path} is a document the assistant reads by conversion; it cannot be edited."
        ));
    }
    let host = host.ok_or_else(|| "the working folder cannot be reached.".to_owned())?;
    let location = host
        .document_location(providers, path)
        .await
        .map_err(|error| error.to_string())?;
    let before = read_text(providers, &location, path).await?;
    let (after, tier) = match_edit(&before, request).map_err(|error| error.to_string())?;
    let change = FileChange::between(path, Some(&before), &after);
    Ok(PendingEdit {
        path: path.to_owned(),
        location,
        after,
        tier,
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
            WriteOptions { overwrite: true },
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

/// The file's text, refused when it is too large or not UTF-8.
async fn read_text(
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
