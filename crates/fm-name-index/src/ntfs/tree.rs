//! The names of one volume, keyed by file record so a moved folder takes its contents along.

use std::collections::HashMap;
use std::io;

use tokio_util::sync::CancellationToken;

use super::mft::{Link, ROOT, Record};
use crate::search::Matcher;

/// The records below this one are the file system's own (`$MFT` and the like).
const FIRST_USER_RECORD: u64 = 16;

#[derive(Default)]
struct Node {
    links: Vec<Link>,
    directory: bool,
}

#[derive(Default)]
pub(crate) struct VolumeTree {
    nodes: HashMap<u64, Node>,
}

/// Why a search has no answer.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum NoAnswer {
    /// The folder is not in the tree.
    UnknownFolder,
    TooMany,
    Cancelled,
}

impl VolumeTree {
    /// Takes in what one record holds, whether it is a file's own or a continuation of one.
    pub(crate) fn add(&mut self, record: u64, found: Record) {
        let file = found.base.unwrap_or(record);
        if file < FIRST_USER_RECORD {
            return;
        }
        let node = self.nodes.entry(file).or_default();
        node.directory |= found.base.is_none() && found.directory;
        for link in found.links {
            if !node.links.contains(&link) {
                node.links.push(link);
            }
        }
    }

    /// Lists a volume of `records` file records. `read` gives the record asked for or, when that
    /// one is not in use, the nearest one before it that is, with its number.
    pub(crate) fn list(
        &mut self,
        records: u64,
        mut read: impl FnMut(u64) -> io::Result<(u64, Option<Record>)>,
    ) -> io::Result<()> {
        let mut wanted = records.checked_sub(1);
        while let Some(at) = wanted {
            let (number, found) = read(at)?;
            if number > at {
                return Err(io::Error::other("a record after the one asked for"));
            }
            if let Some(found) = found {
                self.add(number, found);
            }
            wanted = number.checked_sub(1);
        }
        Ok(())
    }

    /// Reads a changed file again: it may have been renamed, linked, moved or deleted.
    pub(crate) fn refresh(
        &mut self,
        file: u64,
        mut read: impl FnMut(u64) -> io::Result<(u64, Option<Record>)>,
    ) -> io::Result<()> {
        let mut exactly = |at| read(at).map(|(number, found)| found.filter(|_| number == at));
        let Some(own) = exactly(file)?.filter(|own| own.base.is_none()) else {
            self.nodes.remove(&file);
            return Ok(());
        };
        // Without the whole list of its records, what was known is kept; a name that is gone
        // fails to be found when the result is looked at.
        if !own.partial {
            self.nodes.remove(&file);
        }
        let extensions = own.extensions.clone();
        self.add(file, own);
        for extension in extensions.into_iter().filter(|&at| at != file) {
            if let Some(more) = exactly(extension)?.filter(|more| more.base == Some(file)) {
                self.add(extension, more);
            }
        }
        Ok(())
    }

    /// The matches below the folder reached from the volume root by `folder`, each as the names
    /// leading to it from that root.
    pub(crate) fn search(
        &self,
        folder: &[&str],
        needle: &str,
        case_sensitive: bool,
        limit: usize,
        cancellation: &CancellationToken,
    ) -> Result<Vec<Vec<&str>>, NoAnswer> {
        let scope = self.folder(folder).ok_or(NoAnswer::UnknownFolder)?;
        let matcher = Matcher::new(needle, case_sensitive);
        let mut found = Vec::new();
        for (count, link) in self.nodes.values().flat_map(|node| &node.links).enumerate() {
            if count % 4096 == 0 && cancellation.is_cancelled() {
                return Err(NoAnswer::Cancelled);
            }
            if !matcher.matches(&link.name) {
                continue;
            }
            if let Some(path) = self.path_through(link, scope) {
                if found.len() == limit {
                    return Err(NoAnswer::TooMany);
                }
                found.push(path);
            }
        }
        Ok(found)
    }

    fn folder(&self, names: &[&str]) -> Option<u64> {
        names.iter().try_fold(ROOT, |parent, name| {
            let wanted = name.to_lowercase();
            self.nodes
                .iter()
                .find(|(_, node)| {
                    node.directory
                        && node
                            .links
                            .iter()
                            .any(|link| link.parent == parent && link.name.to_lowercase() == wanted)
                })
                .map(|(&file, _)| file)
        })
    }

    /// The path of `link` from the root, or `None` when it does not lie below `scope`.
    fn path_through<'a>(&'a self, link: &'a Link, scope: u64) -> Option<Vec<&'a str>> {
        let mut names = vec![&*link.name];
        let mut parent = link.parent;
        let mut inside = scope == ROOT;
        // NTFS paths are at most 32k characters, so a longer chain is a loop.
        for _ in 0..16_384 {
            inside |= parent == scope;
            if parent == ROOT {
                names.reverse();
                return inside.then_some(names);
            }
            // A folder has one name.
            let above = self.nodes.get(&parent)?.links.first()?;
            names.push(&above.name);
            parent = above.parent;
        }
        None
    }
}
