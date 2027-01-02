//! How records are divided over files, and changing that.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Write as _};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::error::ResearchError;
use crate::files::{READ_BYTES, persist, record_files, refuse_link, temporary};
use crate::known::Head;
use crate::lines::{MAX_LINE_BYTES, next_line};
use crate::record::RecordType;

/// The file of the combined layout when none is named.
pub(crate) const COMBINED_FILE: &str = "records.jsonl";

/// How records are divided over files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Layout {
    /// One file per channel or site.
    #[default]
    PerSource,
    /// One file for everything.
    Combined,
}

/// What changing the layout did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConvertReport {
    /// Lines in the new files.
    pub records: u64,
    /// The files there are now.
    pub files: Vec<PathBuf>,
}

/// The name of the file for a channel in the per-source layout. YouTube ids say nothing to people,
/// so the title is added; a file that already exists for the channel keeps its name.
pub(crate) fn source_file_name(
    kind: RecordType,
    channel: Option<&str>,
    title: Option<&str>,
    existing: &[String],
) -> String {
    let site = match kind {
        RecordType::YoutubeCaptions | RecordType::YoutubeComment => "youtube",
        RecordType::TelegramPost => "telegram",
        RecordType::WebArticle => "web",
    };
    let channel = channel.map(file_safe).filter(|name| !name.is_empty());
    let Some(channel) = channel else {
        return format!("{site}-unknown.jsonl");
    };
    let plain = format!("{site}-{channel}.jsonl");
    if site != "youtube" {
        return plain;
    }
    let ending = format!("-{channel}.jsonl");
    if let Some(name) = existing
        .iter()
        .find(|name| **name == plain || (name.starts_with("youtube-") && name.ends_with(&ending)))
    {
        return name.clone();
    }
    match title.map(slug).filter(|title| !title.is_empty()) {
        Some(title) => format!("{site}-{title}{ending}"),
        None => plain,
    }
}

/// `name` with everything a file system might refuse replaced. Case is kept: ids depend on it.
fn file_safe(name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .take(100)
        .collect();
    safe.trim_matches('.').to_owned()
}

/// Lower-case words joined by dashes; empty for a title without Latin letters or digits.
fn slug(title: &str) -> String {
    let lower = title.to_ascii_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    words
        .join("-")
        .chars()
        .take(40)
        .collect::<String>()
        .trim_end_matches('-')
        .to_owned()
}

/// Divides the records of `folder` over files as `layout` says. Lines are copied as they are. Only
/// files with at least one record of a type we know take part. Safe to repeat after an
/// interruption: until the old files are removed both are there, and equal lines are kept once.
pub(crate) fn convert(
    folder: &Path,
    layout: Layout,
    combined: &str,
) -> Result<ConvertReport, ResearchError> {
    let sources: Vec<PathBuf> = record_files(folder)?
        .into_iter()
        .map(|path| has_records(&path).map(|has| has.then_some(path)))
        .filter_map(Result::transpose)
        .collect::<Result<_, _>>()?;
    // Names are chosen anew, so a renamed file does not decide where records go.
    let mut names: Vec<String> = Vec::new();
    let mut targets: BTreeMap<String, BufWriter<tempfile::NamedTempFile>> = BTreeMap::new();
    let mut seen: HashSet<[u8; 32]> = HashSet::new();
    let mut report = ConvertReport::default();
    for source in &sources {
        let file = File::open(source).map_err(ResearchError::io(source))?;
        let mut reader = BufReader::with_capacity(READ_BYTES, file);
        let mut line = Vec::new();
        while let Some(read) =
            next_line(&mut reader, &mut line, MAX_LINE_BYTES).map_err(ResearchError::io(source))?
        {
            if read.too_long {
                return Err(ResearchError::BadState {
                    path: source.clone(),
                    reason: "a record is too long to move".to_owned(),
                });
            }
            let content = line.strip_suffix(b"\r").unwrap_or(&line);
            if content.iter().all(u8::is_ascii_whitespace)
                || !seen.insert(Sha256::digest(content).into())
            {
                continue;
            }
            let head = Head::parse(content).unwrap_or_default();
            let name = match (layout, head.kind()) {
                (Layout::Combined, _) => combined.to_owned(),
                (Layout::PerSource, Some(kind)) => {
                    let (channel, title) = head.channel();
                    source_file_name(kind, channel, title, &names)
                }
                (Layout::PerSource, None) => "other.jsonl".to_owned(),
            };
            let target = match targets.entry(name) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    let path = folder.join(entry.key());
                    refuse_link(&path)?;
                    // A file that takes no part must not be replaced.
                    if path.exists() && !sources.contains(&path) {
                        return Err(ResearchError::BadSetting(format!(
                            "{} is in the way: it holds no research records",
                            path.display()
                        )));
                    }
                    names.push(entry.key().clone());
                    entry.insert(BufWriter::new(temporary(&path)?))
                }
            };
            target
                .write_all(content)
                .and_then(|()| target.write_all(b"\n"))
                .map_err(ResearchError::io(folder))?;
            report.records += 1;
        }
    }
    let mut ready = Vec::new();
    for (name, writer) in targets {
        let path = folder.join(name);
        let file = writer
            .into_inner()
            .map_err(|error| ResearchError::io(&path)(error.into_error()))?;
        file.as_file()
            .sync_all()
            .map_err(ResearchError::io(&path))?;
        ready.push((file, path));
    }
    // New names first: replacing a source loses nothing only once all its lines are in place.
    ready.sort_by_key(|(_, path)| sources.contains(path));
    for (file, path) in ready {
        persist(file, &path)?;
        report.files.push(path);
    }
    for source in sources {
        if !report.files.contains(&source) {
            fs::remove_file(&source).map_err(ResearchError::io(&source))?;
        }
    }
    report.files.sort();
    Ok(report)
}

/// Whether a file has a record of a type we know among its first lines.
fn has_records(path: &Path) -> Result<bool, ResearchError> {
    const LINES: usize = 100;
    let file = File::open(path).map_err(ResearchError::io(path))?;
    let mut reader = BufReader::with_capacity(READ_BYTES, file);
    let mut line = Vec::new();
    for _ in 0..LINES {
        match next_line(&mut reader, &mut line, MAX_LINE_BYTES).map_err(ResearchError::io(path))? {
            None => return Ok(false),
            Some(_) if Head::parse(&line).is_some_and(|head| head.kind().is_some()) => {
                return Ok(true);
            }
            Some(_) => {}
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_readable_and_stable() {
        let youtube = RecordType::YoutubeCaptions;
        let first = source_file_name(youtube, Some("UCb_P-d"), Some("Jorn Luka: Show!"), &[]);
        assert_eq!(first, "youtube-jorn-luka-show-UCb_P-d.jsonl");
        // A changed title does not start a second file; comments share the channel's file.
        assert_eq!(
            source_file_name(
                RecordType::YoutubeComment,
                Some("UCb_P-d"),
                Some("New name"),
                std::slice::from_ref(&first)
            ),
            first
        );
        assert_eq!(
            source_file_name(youtube, Some("UC1"), Some("Новости"), &[]),
            "youtube-UC1.jsonl"
        );
        assert_eq!(
            source_file_name(
                RecordType::WebArticle,
                Some("news.example:8080/../x"),
                None,
                &[]
            ),
            "web-news.example_8080_.._x.jsonl"
        );
        assert_eq!(
            source_file_name(RecordType::TelegramPost, None, None, &[]),
            "telegram-unknown.jsonl"
        );
    }
}
