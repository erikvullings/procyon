//! Links between notes (task 0531): `[[wikilinks]]` and `[text](relative.md)` links, how they
//! resolve to note files, and how they are rewritten when a note is renamed or moved. Pure text
//! handling; nothing here reads or writes files.

use std::collections::BTreeSet;
use std::ops::Range;

use percent_encoding::{AsciiSet, CONTROLS, percent_decode_str, utf8_percent_encode};

use super::store::{LINK_CHARACTERS, is_note_name};

/// Longest line shown for a link, in characters.
const MAX_SNIPPET_CHARS: usize = 200;
/// Characters a rewritten Markdown destination has to escape.
const DESTINATION: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'(')
    .add(b')')
    .add(b'<')
    .add(b'>')
    .add(b'#')
    .add(b'?')
    .add(b'%')
    .add(b'"');

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LinkKind {
    Wiki,
    Markdown,
}

/// One link in a note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Link {
    pub(crate) kind: LinkKind,
    /// The target without its `#fragment`; percent-decoded for Markdown links.
    pub(crate) target: String,
    /// Where the target is written in the text.
    pub(crate) span: Range<usize>,
    /// Zero-based line number.
    pub(crate) line: usize,
    /// A Markdown destination written as `<…>`, which needs no escaping.
    angled: bool,
}

/// The links of `text` outside fenced and indented code blocks and inline code.
pub(crate) fn parse_links(text: &str) -> Vec<Link> {
    let mut links = Vec::new();
    let mut blocks = CodeBlocks::default();
    // A byte order mark is not part of the first line.
    let mut offset = text.len() - text.trim_start_matches('\u{feff}').len();
    for (number, raw) in text[offset..].split_inclusive('\n').enumerate() {
        let line = raw.trim_end_matches(['\n', '\r']);
        if !blocks.is_code(line) {
            scan_line(line, offset, number, &mut links);
        }
        offset += raw.len();
    }
    links
}

/// Which lines are code, told line by line (the CommonMark rules that matter for links).
struct CodeBlocks {
    /// The character and length that opened the fence we are in.
    fence: Option<(char, usize)>,
    /// Where the text of the current list item starts.
    list: Option<usize>,
    /// Whether indented code may start here: not in the middle of a paragraph.
    may_indent: bool,
}

impl Default for CodeBlocks {
    fn default() -> Self {
        Self {
            fence: None,
            list: None,
            may_indent: true,
        }
    }
}

impl CodeBlocks {
    fn is_code(&mut self, line: &str) -> bool {
        let trimmed = line.trim_start_matches([' ', '\t']);
        let indent = line[..line.len() - trimmed.len()]
            .chars()
            .fold(0, |width, c| match c {
                '\t' => width / 4 * 4 + 4,
                _ => width + 1,
            });
        if let Some((mark, length)) = self.fence {
            let run = trimmed.chars().take_while(|&c| c == mark).count();
            // Marks are ASCII, so the run is as long in bytes as in characters.
            if indent < self.code_indent() && run >= length && trimmed[run..].trim().is_empty() {
                self.fence = None;
                self.may_indent = true;
            }
            return true;
        }
        if trimmed.is_empty() {
            self.may_indent = true;
            return false;
        }
        if indent >= self.code_indent() {
            // Otherwise it continues the paragraph above.
            return self.may_indent;
        }
        if let Some(width) = list_marker(trimmed) {
            self.list = Some(indent + width);
        } else if self.list.is_some_and(|text| indent < text) && self.may_indent {
            self.list = None;
        }
        if let Some(fence) = opening_fence(trimmed) {
            self.fence = Some(fence);
            return true;
        }
        self.may_indent = trimmed.starts_with('#');
        false
    }

    fn code_indent(&self) -> usize {
        self.list.map_or(4, |text| text + 4)
    }
}

/// The fence a line opens: three or more backticks or tildes; after backticks the info string
/// holds none (that would be inline code).
fn opening_fence(trimmed: &str) -> Option<(char, usize)> {
    let mark = trimmed.chars().next().filter(|&c| c == '`' || c == '~')?;
    let length = trimmed.chars().take_while(|&c| c == mark).count();
    (length >= 3 && !(mark == '`' && trimmed[length..].contains('`'))).then_some((mark, length))
}

/// The width of a list marker and its space, when the line starts a list item.
fn list_marker(trimmed: &str) -> Option<usize> {
    let digits = trimmed.chars().take_while(char::is_ascii_digit).count();
    let marker = match trimmed[digits..].chars().next()? {
        '-' | '*' | '+' if digits == 0 => 1,
        '.' | ')' if (1..=9).contains(&digits) => digits + 1,
        _ => return None,
    };
    trimmed[marker..]
        .starts_with([' ', '\t'])
        .then_some(marker + 1)
}

/// The line `number` of `text`, shortened for a list.
pub(crate) fn snippet(text: &str, number: usize) -> String {
    let line = text.lines().nth(number).unwrap_or_default().trim();
    line.chars().take(MAX_SNIPPET_CHARS).collect()
}

fn scan_line(line: &str, offset: usize, number: usize, links: &mut Vec<Link>) {
    let bytes = line.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' => index += 2,
            b'`' => {
                let run = bytes[index..].iter().take_while(|&&b| b == b'`').count();
                let ticks = &line[index..index + run];
                // An unmatched run of backticks is ordinary text.
                index += run + line[index + run..].find(ticks).map_or(0, |end| end + run);
            }
            b'[' if bytes.get(index + 1) == Some(&b'[') => {
                let start = index + 2;
                let Some(length) = line[start..].find("]]") else {
                    index += 2;
                    continue;
                };
                let inner = &line[start..start + length];
                let target = inner.split(['#', '|']).next().unwrap_or_default();
                if !target.trim().is_empty() && !target.starts_with(char::is_whitespace) {
                    let target = target.trim_end();
                    links.push(Link {
                        kind: LinkKind::Wiki,
                        target: target.to_owned(),
                        span: offset + start..offset + start + target.len(),
                        line: number,
                        angled: false,
                    });
                }
                index = start + length + 2;
            }
            b']' if bytes.get(index + 1) == Some(&b'(') => {
                let start = index + 2;
                if let Some(link) = markdown_destination(line, start, offset, number) {
                    links.push(link);
                }
                index = start;
            }
            _ => index += 1,
        }
    }
}

fn markdown_destination(line: &str, start: usize, offset: usize, number: usize) -> Option<Link> {
    let rest = &line[start..];
    let (begin, raw, angled) = if let Some(inner) = rest.strip_prefix('<') {
        (start + 1, &inner[..inner.find('>')?], true)
    } else {
        let mut depth = 0usize;
        let mut end = None;
        for (position, character) in rest.char_indices() {
            match character {
                '(' => depth += 1,
                ')' if depth == 0 => {
                    end = Some(position);
                    break;
                }
                ')' => depth -= 1,
                c if c.is_whitespace() => {
                    end = Some(position);
                    break;
                }
                _ => {}
            }
        }
        (start, &rest[..end?], false)
    };
    let path = raw.split('#').next().unwrap_or_default();
    if path.is_empty() || has_scheme(path) {
        return None;
    }
    let target = percent_decode_str(path).decode_utf8().ok()?.into_owned();
    Some(Link {
        kind: LinkKind::Markdown,
        target,
        span: offset + begin..offset + begin + path.len(),
        line: number,
        angled,
    })
}

/// `scheme:` (also a drive letter): not a path relative to the note.
fn has_scheme(path: &str) -> bool {
    path.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
    })
}

/// The folder part of a note path, `""` for the notes folder itself.
pub(crate) fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

fn name_of(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

fn without_extension(path: &str) -> &str {
    if is_note_name(name_of(path)) {
        path.rsplit_once('.').map_or(path, |(stem, _)| stem)
    } else {
        path
    }
}

/// `target` seen from `folder`, as a path inside the notes folder; `None` when it leaves it.
fn join(folder: &str, target: &str) -> Option<String> {
    let mut parts: Vec<&str> = match target.strip_prefix('/') {
        Some(_) => Vec::new(),
        None => folder.split('/').filter(|p| !p.is_empty()).collect(),
    };
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// The path from `folder` to `path`, both inside the notes folder.
fn relative(folder: &str, path: &str) -> String {
    let from: Vec<&str> = folder.split('/').filter(|p| !p.is_empty()).collect();
    let to: Vec<&str> = path.split('/').collect();
    let common = from
        .iter()
        .zip(&to[..to.len() - 1])
        .take_while(|(a, b)| a == b)
        .count();
    let mut parts = vec![".."; from.len() - common];
    parts.extend(&to[common..]);
    parts.join("/")
}

/// The note a link in `source` points at, among `notes`.
pub(crate) fn resolve(link: &Link, source: &str, notes: &BTreeSet<String>) -> Option<String> {
    match link.kind {
        LinkKind::Markdown => {
            let path = join(folder_of(source), &link.target)?;
            notes.get(&path).cloned().or_else(|| {
                let lower = path.to_lowercase();
                notes.iter().find(|n| n.to_lowercase() == lower).cloned()
            })
        }
        LinkKind::Wiki => resolve_wiki(&link.target, source, notes),
    }
}

/// Obsidian's rule: by name (or path suffix), case-insensitive; a note in the same folder wins,
/// then the shortest path.
fn resolve_wiki(target: &str, source: &str, notes: &BTreeSet<String>) -> Option<String> {
    // A leading `/` names one note from the notes folder itself.
    let rooted = target.starts_with('/');
    let wanted = target.trim_start_matches('/').to_lowercase();
    let with_extension = is_note_name(name_of(&wanted));
    notes
        .iter()
        .filter(|note| {
            let lower = note.to_lowercase();
            let candidate = if with_extension {
                lower.as_str()
            } else {
                without_extension(&lower)
            };
            candidate
                .strip_suffix(wanted.as_str())
                .is_some_and(|rest| rest.is_empty() || (!rooted && rest.ends_with('/')))
        })
        .min_by_key(|note| {
            (
                folder_of(note) != folder_of(source),
                note.matches('/').count(),
                (*note).clone(),
            )
        })
        .cloned()
}

/// One note renamed or moved.
pub(crate) struct Relocation<'a> {
    pub(crate) from: &'a str,
    pub(crate) to: &'a str,
    /// The notes before the change.
    pub(crate) before: &'a BTreeSet<String>,
}

/// A line that changes, for the preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChangedLine {
    pub(crate) line: usize,
    pub(crate) before: String,
    pub(crate) after: String,
}

/// `text` of the note `source` with its links updated for `change`; `None` when none changes.
/// For the moved note itself its relative links are adjusted to the new folder too.
pub(crate) fn rewrite(
    text: &str,
    source: &str,
    change: &Relocation<'_>,
) -> Option<(String, Vec<ChangedLine>)> {
    let new_source = if source == change.from {
        change.to
    } else {
        source
    };
    let mut after_notes = change.before.clone();
    after_notes.remove(change.from);
    after_notes.insert(change.to.to_owned());

    let mut edits = Vec::new();
    for link in parse_links(text) {
        let resolved = resolve(&link, source, change.before);
        let points_at_moved = resolved.as_deref() == Some(change.from);
        // The note the link has to keep reaching.
        let expected = resolved.map(|note| {
            if points_at_moved {
                change.to.to_owned()
            } else {
                note
            }
        });
        // Whether the change would make it reach another note, or none.
        let retargeted = expected.is_some() && resolve(&link, new_source, &after_notes) != expected;
        let target = match link.kind {
            LinkKind::Wiki => {
                let Some(expected) = expected.filter(|note| {
                    (points_at_moved || retargeted) && !note.contains(LINK_CHARACTERS)
                }) else {
                    continue;
                };
                let old = if points_at_moved {
                    change.from
                } else {
                    &expected
                };
                wiki_target(&link, new_source, old, &expected, &after_notes)
            }
            LinkKind::Markdown => {
                let written = join(folder_of(source), &link.target);
                let destination = if points_at_moved {
                    expected
                } else if source == change.from && !link.target.starts_with('/') && !retargeted {
                    written
                } else if retargeted {
                    expected
                } else {
                    continue;
                };
                let Some(destination) = destination else {
                    continue;
                };
                // A link that still reaches its target stays as it was written.
                if !retargeted
                    && join(folder_of(new_source), &link.target).as_deref() == Some(&destination)
                {
                    continue;
                }
                let path = if link.target.starts_with('/') {
                    format!("/{destination}")
                } else {
                    relative(folder_of(new_source), &destination)
                };
                if link.angled {
                    path
                } else {
                    path.split('/')
                        .map(|part| utf8_percent_encode(part, DESTINATION).to_string())
                        .collect::<Vec<_>>()
                        .join("/")
                }
            }
        };
        if text[link.span.clone()] != target {
            edits.push((link, target));
        }
    }
    if edits.is_empty() {
        return None;
    }
    let mut updated = text.to_owned();
    for (link, target) in edits.iter().rev() {
        updated.replace_range(link.span.clone(), target);
    }
    let mut lines: Vec<usize> = edits.iter().map(|(link, _)| link.line).collect();
    lines.dedup();
    let changes = lines
        .into_iter()
        .map(|line| ChangedLine {
            line,
            before: snippet(text, line),
            after: snippet(&updated, line),
        })
        .collect();
    Some((updated, changes))
}

/// How a wiki link to the note that was at `old` and is now at `new` is written: as short as
/// still resolves there.
fn wiki_target(
    link: &Link,
    new_source: &str,
    old: &str,
    new: &str,
    after: &BTreeSet<String>,
) -> String {
    let keeps_extension = is_note_name(name_of(&link.target));
    let shaped = |path: &str| {
        if keeps_extension {
            path.to_owned()
        } else {
            without_extension(path).to_owned()
        }
    };
    if !link.target.contains('/') {
        let short = shaped(name_of(new));
        // The same name (a pure move) is left as written, whatever its case.
        let written = if shaped(name_of(old)).to_lowercase() == short.to_lowercase() {
            link.target.clone()
        } else {
            short
        };
        if resolve_wiki(&written, new_source, after).as_deref() == Some(new) {
            return written;
        }
    }
    let full = shaped(new);
    if resolve_wiki(&full, new_source, after).as_deref() == Some(new) {
        full
    } else {
        format!("/{full}")
    }
}

#[cfg(test)]
mod tests;
