//! `.editorconfig` for the in-app editor (task 0512): the chain of files above the edited one, up
//! to the first with `root = true`, resolved to the properties the editor applies.

use std::collections::HashMap;

use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1252};
use fm_domain::{EntryId, EntryKind, Location};
use fm_transport_dto::{EditorConfigDto, IndentStyleDto, TextLineEndingDto};
use fm_vfs::{EntryRef, FileSystemProvider};
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

/// Configuration files looked at above one file; a guard against a looping parent chain.
const MAX_DEPTH: usize = 40;
/// A larger `.editorconfig` is not a configuration file and is ignored.
const MAX_CONFIG_BYTES: u64 = 64 * 1024;
/// The widest indent or tab accepted.
const MAX_WIDTH: u32 = 16;
/// A bound on how many globs one pattern is rewritten into.
const MAX_VARIANTS: usize = 64;
/// The most numbers a `{from..to}` glob range expands to.
const MAX_RANGE_ITEMS: i64 = 1000;
/// A longer section pattern is ignored: no real one comes close.
const MAX_PATTERN_BYTES: usize = 1024;
/// The longest a pattern may grow by writing out its ranges.
const MAX_EXPANDED_BYTES: usize = 16 * 1024;
/// The most `**` glued to other text in one pattern; each doubles the globs and recurses once.
const MAX_GLUED_STARS: usize = 6;

#[derive(Debug)]
struct Section {
    pattern: String,
    properties: Vec<(String, String)>,
}

#[derive(Debug, Default)]
struct ConfigFile {
    root: bool,
    sections: Vec<Section>,
}

fn parse(text: &str) -> ConfigFile {
    let mut config = ConfigFile::default();
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        if let Some(pattern) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            config.sections.push(Section {
                pattern: pattern.to_owned(),
                properties: Vec::new(),
            });
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim().to_ascii_lowercase();
        match config.sections.last_mut() {
            Some(section) => section.properties.push((key, value)),
            None if key == "root" => config.root = value == "true",
            None => {}
        }
    }
    config
}

/// `{1..3}` written out as `{1,2,3}`; globset has no numeric ranges. `None` once the result would
/// pass [`MAX_EXPANDED_BYTES`].
fn expand_ranges(pattern: &str) -> Option<String> {
    let mut expanded = String::with_capacity(pattern.len());
    let mut rest = pattern;
    while let Some(open) = rest.find('{') {
        expanded.push_str(&rest[..=open]);
        rest = &rest[open + 1..];
        let Some(close) = rest.find('}') else {
            break;
        };
        let range = rest[..close].split_once("..").and_then(|(from, to)| {
            Some((from.parse::<i64>().ok()?, to.parse::<i64>().ok()?))
                .filter(|(from, to)| (0..MAX_RANGE_ITEMS).contains(&to.saturating_sub(*from)))
        });
        if let Some((from, to)) = range {
            let items: Vec<String> = (from..=to).map(|number| number.to_string()).collect();
            expanded.push_str(&items.join(","));
            rest = &rest[close..];
        }
        if expanded.len() > MAX_EXPANDED_BYTES {
            return None;
        }
    }
    expanded.push_str(rest);
    (expanded.len() <= MAX_EXPANDED_BYTES).then_some(expanded)
}

/// A `**` that is not a whole path segment.
fn is_glued(pattern: &str, at: usize) -> bool {
    let before = &pattern[..at];
    let after = &pattern[at + 2..];
    !(before.is_empty() || before.ends_with('/')) || !(after.is_empty() || after.starts_with('/'))
}

/// An editorconfig `**` crosses folders wherever it stands, while globset only does so as a whole
/// path segment: a glued one is written as both "within a name" and "across folders".
fn glob_variants(pattern: &str) -> Vec<String> {
    let glued = pattern
        .match_indices("**")
        .find(|(at, _)| is_glued(pattern, *at));
    let Some((at, _)) = glued else {
        return vec![pattern.to_owned()];
    };
    let (before, after) = (&pattern[..at], &pattern[at + 2..]);
    let mut variants = Vec::new();
    for rest in glob_variants(after).into_iter().take(MAX_VARIANTS / 2) {
        variants.push(format!("{before}*{rest}"));
        variants.push(format!("{before}*/**/*{rest}"));
    }
    variants
}

/// Whether a section's glob covers `path`, the file relative to the `.editorconfig`'s folder. A
/// pattern without a `/` matches the name at any depth.
fn matches(pattern: &str, path: &str) -> bool {
    // A hostile file must not exhaust the stack or the memory.
    if pattern.len() > MAX_PATTERN_BYTES {
        return false;
    }
    let anchored = if pattern.contains('/') {
        pattern.trim_start_matches('/').to_owned()
    } else {
        format!("**/{pattern}")
    };
    let Some(expanded) = expand_ranges(&anchored) else {
        return false;
    };
    let glued = expanded
        .match_indices("**")
        .filter(|(at, _)| is_glued(&expanded, *at))
        .count();
    if glued > MAX_GLUED_STARS {
        return false;
    }
    glob_variants(&expanded).iter().any(|variant| {
        globset::GlobBuilder::new(variant)
            .literal_separator(true)
            .backslash_escape(true)
            .build()
            .is_ok_and(|glob| glob.compile_matcher().is_match(path))
    })
}

fn width(value: Option<&String>) -> Option<u32> {
    value?
        .parse()
        .ok()
        .filter(|width| (1..=MAX_WIDTH).contains(width))
}

/// `configs` are ordered nearest first, each with the file's path relative to it.
fn resolve(configs: &[(ConfigFile, String)]) -> EditorConfigDto {
    let mut properties: HashMap<&str, &String> = HashMap::new();
    for (config, path) in configs.iter().rev() {
        for section in &config.sections {
            if !matches(&section.pattern, path) {
                continue;
            }
            for (key, value) in &section.properties {
                if value == "unset" {
                    properties.remove(key.as_str());
                } else {
                    properties.insert(key, value);
                }
            }
        }
    }
    let flag = |key: &str| {
        properties
            .get(key)
            .and_then(|value| value.parse::<bool>().ok())
    };
    let indent_style = match properties.get("indent_style").map(|value| value.as_str()) {
        Some("tab") => Some(IndentStyleDto::Tab),
        Some("space") => Some(IndentStyleDto::Space),
        _ => None,
    };
    let declared_tab = width(properties.get("tab_width").copied());
    let declared_indent = properties.get("indent_size").copied();
    let indent_size = match declared_indent.map(String::as_str) {
        Some("tab") => declared_tab,
        _ => width(declared_indent),
    };
    EditorConfigDto {
        indent_style,
        indent_size,
        tab_width: declared_tab.or(indent_size),
        end_of_line: match properties.get("end_of_line").map(|value| value.as_str()) {
            Some("lf") => Some(TextLineEndingDto::Lf),
            Some("crlf") => Some(TextLineEndingDto::Crlf),
            Some("cr") => Some(TextLineEndingDto::Cr),
            _ => None,
        },
        insert_final_newline: flag("insert_final_newline"),
        trim_trailing_whitespace: flag("trim_trailing_whitespace"),
        charset: properties.get("charset").map(|value| (*value).clone()),
    }
}

async fn read_config(provider: &dyn FileSystemProvider, location: Location) -> Option<ConfigFile> {
    let entry = EntryRef {
        id: EntryId::new(),
        location,
    };
    let cancellation = CancellationToken::new();
    let summary = provider.inspect(&entry, cancellation.clone()).await.ok()?;
    if summary.kind != EntryKind::File {
        return None;
    }
    let reader = provider.open_read(&entry, cancellation).await.ok()?;
    let mut bytes = Vec::new();
    reader
        .take(MAX_CONFIG_BYTES + 1)
        .read_to_end(&mut bytes)
        .await
        .ok()?;
    (bytes.len() as u64 <= MAX_CONFIG_BYTES).then(|| parse(&String::from_utf8_lossy(&bytes)))
}

/// The properties that apply to `file`; `None` when no `.editorconfig` says anything about it.
/// An unreadable configuration file is skipped: it must never stop a file from opening.
pub(crate) async fn load(
    provider: &dyn FileSystemProvider,
    file: &Location,
) -> Option<EditorConfigDto> {
    let mut relative = file.name().ok()?;
    let mut folder = file.parent().ok()??;
    let mut configs = Vec::new();
    for _ in 0..MAX_DEPTH {
        if let Ok(candidate) = folder.join(".editorconfig")
            && let Some(config) = read_config(provider, candidate).await
        {
            let root = config.root;
            configs.push((config, relative.clone()));
            if root {
                break;
            }
        }
        let Ok(Some(parent)) = folder.parent() else {
            break;
        };
        let Ok(name) = folder.name() else {
            break;
        };
        relative = format!("{name}/{relative}");
        folder = parent;
    }
    let resolved = resolve(&configs);
    (resolved != EditorConfigDto::default()).then_some(resolved)
}

/// How to read a file whose folder declares a `charset`: the encoding and whether saving writes
/// a byte order mark. `None` keeps what was detected, which is the answer whenever the bytes
/// themselves say what they are.
pub(crate) fn charset_override(
    charset: &str,
    bytes: &[u8],
    detected: &'static Encoding,
    detected_bom: usize,
) -> Option<(&'static Encoding, bool)> {
    let (declared, mark) = match charset {
        "utf-8" => (UTF_8, false),
        "utf-8-bom" => (UTF_8, true),
        "latin1" => (WINDOWS_1252, false),
        "utf-16be" => (UTF_16BE, true),
        "utf-16le" => (UTF_16LE, true),
        _ => return None,
    };
    if bytes.is_empty() {
        return Some((declared, mark));
    }
    if detected_bom > 0 || declared == UTF_16BE || declared == UTF_16LE {
        return None;
    }
    if bytes.iter().all(|byte| byte.is_ascii() && *byte != 0) {
        return Some((declared, mark));
    }
    let guessed = detected != UTF_8 && detected != UTF_16LE && detected != UTF_16BE;
    (guessed && declared == WINDOWS_1252).then_some((declared, false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_vfs_local::LocalFileSystemProvider;

    fn resolved(text: &str, path: &str) -> EditorConfigDto {
        resolve(&[(parse(text), path.to_owned())])
    }

    #[test]
    fn sections_apply_by_glob_and_later_ones_win() {
        let text = "root = true\n[*]\nindent_style = tab\nend_of_line = lf\n\
                    [*.{js,ts}]\nindent_style = space\nindent_size = 2\n";
        let config = resolved(text, "src/app.ts");
        assert_eq!(config.indent_style, Some(IndentStyleDto::Space));
        assert_eq!(config.indent_size, Some(2));
        assert_eq!(config.tab_width, Some(2));
        assert_eq!(config.end_of_line, Some(TextLineEndingDto::Lf));
        assert_eq!(
            resolved(text, "src/app.rs").indent_style,
            Some(IndentStyleDto::Tab)
        );
    }

    #[test]
    fn globs_follow_the_editorconfig_rules() {
        assert!(matches("*.py", "a/b/c.py"));
        assert!(!matches("src/*.py", "src/deep/c.py"));
        assert!(matches("src/**.py", "src/deep/c.py"));
        assert!(matches("src/**.py", "src/c.py"));
        assert!(matches("a**z.txt", "a/b/z.txt"));
        assert!(!matches("src/**.py", "lib/c.py"));
        assert!(matches("/Makefile", "Makefile"));
        assert!(!matches("/Makefile", "sub/Makefile"));
        assert!(matches("file{1..3}.txt", "file2.txt"));
        assert!(!matches("file{1..3}.txt", "file4.txt"));
        assert!(matches("[!a]?.c", "bz.c"));
        assert!(matches("{package.json,.travis.yml}", "package.json"));
    }

    #[test]
    fn hostile_patterns_are_skipped() {
        let stars = "a**".repeat(21_000);
        assert!(!matches(&stars, "a"));
        assert!(!matches(&format!("{}*", "a**".repeat(7)), "aaaaaaa"));
        assert!(matches(&"a**".repeat(6), "aaaaaa"));
        let ranges = "{0..999}".repeat(100);
        assert!(expand_ranges(&ranges).is_none());
        assert!(!matches(&ranges, "0"));
        assert!(!matches(&"a".repeat(2000), &"a".repeat(2000)));
    }

    #[test]
    fn unknown_and_unset_values_are_ignored() {
        let config = resolved(
            "[*]\nindent_size = 400\nend_of_line = crlf\ntrim_trailing_whitespace = yes\n\
             insert_final_newline = TRUE\n[*.md]\nend_of_line = unset\n",
            "a.md",
        );
        assert_eq!(
            config,
            EditorConfigDto {
                insert_final_newline: Some(true),
                ..EditorConfigDto::default()
            }
        );
    }

    #[tokio::test]
    async fn the_chain_stops_at_root_and_nearer_files_win() {
        let dir = tempfile::tempdir().expect("temp dir");
        let project = dir.path().join("project");
        let nested = project.join("src");
        std::fs::create_dir_all(&nested).expect("folders");
        std::fs::write(
            dir.path().join(".editorconfig"),
            "[*]\nend_of_line = crlf\n",
        )
        .expect("outer");
        std::fs::write(
            project.join(".editorconfig"),
            "root = true\n[*]\nindent_size = 8\ninsert_final_newline = true\n",
        )
        .expect("project");
        std::fs::write(
            nested.join(".editorconfig"),
            "[*.py]\nindent_style = space\nindent_size = 2\n",
        )
        .expect("nested");
        let file = Location::from_native_path(&nested.join("main.py")).expect("location");

        let config = load(&LocalFileSystemProvider, &file)
            .await
            .expect("configuration");

        assert_eq!(config.indent_size, Some(2));
        assert_eq!(config.indent_style, Some(IndentStyleDto::Space));
        assert_eq!(config.insert_final_newline, Some(true));
        assert_eq!(config.end_of_line, None, "outside the root");
    }

    #[test]
    fn a_declared_charset_never_contradicts_the_bytes() {
        let read = |charset, bytes: &[u8], detected| charset_override(charset, bytes, detected, 0);
        assert_eq!(read("latin1", b"", UTF_8), Some((WINDOWS_1252, false)));
        assert_eq!(read("utf-8-bom", b"ascii", UTF_8), Some((UTF_8, true)));
        assert_eq!(read("utf-16le", b"ascii", UTF_8), None);
        assert_eq!(read("latin1", "é".as_bytes(), UTF_8), None);
        assert_eq!(
            read("latin1", b"\xe9", encoding_rs::KOI8_R),
            Some((WINDOWS_1252, false))
        );
        assert_eq!(read("utf-8", b"\xe9", WINDOWS_1252), None);
        assert_eq!(charset_override("latin1", b"\xef\xbb\xbfa", UTF_8, 3), None);
    }
}
