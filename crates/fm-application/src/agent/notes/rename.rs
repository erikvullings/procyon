//! Renaming or moving a note (task 0531): which notes change and how, as a preview identified by
//! a token. Applying it is an operation (see `rename_executor`), which is what makes it undoable.

use std::collections::BTreeSet;

use fm_domain::Location;
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use super::links::{ChangedLine, Relocation, rewrite};
use super::store::{MAX_NOTE_BYTES, MAX_WALK_FILES, NotesError, NotesStore};

/// One note whose links are rewritten.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NoteRewrite {
    /// Path before the rename.
    pub(crate) path: String,
    /// Location before the rename.
    pub(crate) location: Location,
    /// Hash of the text the preview was made from.
    pub(crate) before_hash: [u8; 32],
    pub(crate) text: String,
    pub(crate) lines: Vec<ChangedLine>,
}

/// A rename or move with its link updates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NoteRenamePlan {
    pub(crate) root: Location,
    pub(crate) from_path: String,
    pub(crate) from: Location,
    pub(crate) to_path: String,
    pub(crate) to: Location,
    pub(crate) rewrites: Vec<NoteRewrite>,
    pub(crate) token: String,
}

/// The hash a note's text is compared by.
pub(crate) fn content_hash(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// Plans moving the note at `from` to `to`, both inside the notes folder.
pub(crate) async fn plan_rename(
    store: &NotesStore,
    from: &Location,
    to: &Location,
) -> Result<NoteRenamePlan, NotesError> {
    let from_path = store
        .path_of(from)
        .await
        .ok_or_else(|| NotesError::NotAvailable(from.name().unwrap_or_default()))?;
    let from = store.locate(&from_path).await?;
    let (to_path, to) = store.destination(to).await?;
    // A change of case only is the same file on a case-insensitive disk.
    if from_path == to_path
        || (from_path.to_lowercase() != to_path.to_lowercase() && store.exists(&to).await)
    {
        return Err(NotesError::Exists(to_path));
    }
    let files = store.walk(&CancellationToken::new()).await;
    if files.len() >= MAX_WALK_FILES {
        return Err(NotesError::TooMany);
    }
    let before: BTreeSet<String> = files.iter().map(|file| file.path.clone()).collect();
    let change = Relocation {
        from: &from_path,
        to: &to_path,
        before: &before,
    };
    let mut rewrites = Vec::new();
    for file in &files {
        // A note that cannot be read as text cannot hold links Procyon could rewrite.
        let Ok(text) = store
            .read_text(&file.location, MAX_NOTE_BYTES, &file.path)
            .await
        else {
            continue;
        };
        if let Some((updated, lines)) = rewrite(&text, &file.path, &change) {
            rewrites.push(NoteRewrite {
                path: file.path.clone(),
                location: file.location.clone(),
                before_hash: content_hash(text.as_bytes()),
                text: updated,
                lines,
            });
        }
    }
    let mut hasher = Sha256::new();
    for part in [&from_path, &to_path] {
        hasher.update(part.as_bytes());
        hasher.update([0]);
    }
    for rewrite in &rewrites {
        hasher.update(rewrite.path.as_bytes());
        hasher.update([0]);
        hasher.update(rewrite.before_hash);
        hasher.update(content_hash(rewrite.text.as_bytes()));
    }
    let token = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok(NoteRenamePlan {
        root: store.root().clone(),
        from_path,
        from,
        to_path,
        to,
        rewrites,
        token,
    })
}
