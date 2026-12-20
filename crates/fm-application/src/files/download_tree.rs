//! Lists what a "download as ZIP" request contains (task 0527).
//!
//! Walks the selected files and folders through the VFS provider, so a ZIP of an SFTP folder
//! works like a ZIP of a local one. Symlinks are skipped: following one could leave the
//! accessible roots the host checked for the selection itself.

use fm_domain::{EntryId, EntryKind, Location};
use fm_vfs::{EntryRef, ListOptions, ProviderRegistry};
use tokio_util::sync::CancellationToken;

use crate::error::ApplicationError;

/// Most files one ZIP may hold; a bigger selection is refused up front.
pub const MAX_DOWNLOAD_FILES: usize = 100_000;
/// Deepest folder nesting walked.
const MAX_DEPTH: usize = 64;

/// One file to place in the ZIP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadEntry {
    /// Name inside the archive, `/`-separated, never absolute and never containing `..`.
    pub archive_path: String,
    /// Where the file is read from.
    pub location: Location,
    /// Size in bytes, when the provider reports it.
    pub size: Option<u64>,
}

/// Lists every regular file under `roots`, each placed under its own name in the archive.
pub async fn collect_download_entries(
    providers: &ProviderRegistry,
    roots: &[Location],
    cancellation: &CancellationToken,
) -> Result<Vec<DownloadEntry>, ApplicationError> {
    let mut entries = Vec::new();
    let mut used_roots = std::collections::HashSet::new();
    for root in roots {
        let provider = providers.resolve(root)?;
        let summary = provider
            .inspect(
                &EntryRef {
                    id: EntryId::new(),
                    location: root.clone(),
                },
                cancellation.clone(),
            )
            .await?;
        let name = unique_name(&mut used_roots, safe_name(&summary.name));
        match summary.kind {
            EntryKind::File => push(
                &mut entries,
                DownloadEntry {
                    archive_path: name,
                    location: root.clone(),
                    size: summary.size,
                },
            )?,
            EntryKind::Directory => {
                let mut pending = vec![(root.clone(), name, 0usize)];
                while let Some((directory, prefix, depth)) = pending.pop() {
                    if depth >= MAX_DEPTH {
                        continue;
                    }
                    let mut options = ListOptions::default();
                    loop {
                        let page = provider
                            .list(&directory, options.clone(), cancellation.clone())
                            .await?;
                        for child in page.entries {
                            let path = format!("{prefix}/{}", safe_name(&child.name));
                            match child.kind {
                                EntryKind::File => push(
                                    &mut entries,
                                    DownloadEntry {
                                        archive_path: path,
                                        location: child.location,
                                        size: child.size,
                                    },
                                )?,
                                EntryKind::Directory => {
                                    pending.push((child.location, path, depth + 1));
                                }
                                EntryKind::Symlink => {}
                            }
                        }
                        match page.continuation_token {
                            Some(token) if page.has_more => {
                                options.continuation_token = Some(token);
                            }
                            _ => break,
                        }
                    }
                }
            }
            EntryKind::Symlink => {}
        }
    }
    Ok(entries)
}

fn push(entries: &mut Vec<DownloadEntry>, entry: DownloadEntry) -> Result<(), ApplicationError> {
    if entries.len() >= MAX_DOWNLOAD_FILES {
        return Err(ApplicationError::InvalidRequest(format!(
            "a download may hold at most {MAX_DOWNLOAD_FILES} files"
        )));
    }
    entries.push(entry);
    Ok(())
}

/// One path segment that cannot climb out of the archive.
fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | '\0') {
                '_'
            } else {
                c
            }
        })
        .collect();
    match cleaned.as_str() {
        "" | "." | ".." => "_".to_owned(),
        _ => cleaned,
    }
}

/// `name`, or `name (2)`, `name (3)`… when two selected items share a name, so one never
/// shadows the other inside the archive.
fn unique_name(used: &mut std::collections::HashSet<String>, name: String) -> String {
    let mut candidate = name.clone();
    let mut number = 1;
    while !used.insert(candidate.clone()) {
        number += 1;
        candidate = match name.rfind('.').filter(|&dot| dot > 0) {
            Some(dot) => format!("{} ({number}){}", &name[..dot], &name[dot..]),
            None => format!("{name} ({number})"),
        };
    }
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_named_selections_do_not_shadow_each_other() {
        let mut used = std::collections::HashSet::new();
        let names: Vec<_> = ["a.txt", "a.txt", "a.txt", "dir", "dir"]
            .into_iter()
            .map(|n| unique_name(&mut used, n.to_owned()))
            .collect();
        assert_eq!(names, ["a.txt", "a (2).txt", "a (3).txt", "dir", "dir (2)"]);
    }

    #[test]
    fn names_cannot_climb_out_of_the_archive() {
        assert_eq!(safe_name(".."), "_");
        assert_eq!(safe_name("a/b"), "a_b");
        assert_eq!(safe_name("a\\b"), "a_b");
        assert_eq!(safe_name("ok.txt"), "ok.txt");
    }

    #[tokio::test]
    async fn walks_files_and_folders_and_skips_nothing_else() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("tree/sub")).unwrap();
        std::fs::write(root.path().join("tree/a.txt"), b"a").unwrap();
        std::fs::write(root.path().join("tree/sub/b.txt"), b"bb").unwrap();
        std::fs::write(root.path().join("single.txt"), b"s").unwrap();
        let mut providers = ProviderRegistry::new();
        providers.register(std::sync::Arc::new(
            fm_vfs_local::LocalFileSystemProvider::new(),
        ));
        let roots = [
            Location::from_native_path(&root.path().join("tree")).unwrap(),
            Location::from_native_path(&root.path().join("single.txt")).unwrap(),
        ];

        let mut entries = collect_download_entries(&providers, &roots, &CancellationToken::new())
            .await
            .unwrap();
        entries.sort_by(|a, b| a.archive_path.cmp(&b.archive_path));
        let paths: Vec<_> = entries.iter().map(|e| e.archive_path.as_str()).collect();
        assert_eq!(paths, ["single.txt", "tree/a.txt", "tree/sub/b.txt"]);
    }
}
