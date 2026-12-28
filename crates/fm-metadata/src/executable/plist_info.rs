//! A macOS or iOS bundle's `Info.plist`, XML or binary.

use std::io::Cursor;

use super::{ExecutableError, ExecutableInfo, FactField, push};

/// Largest property list read. Real ones are a few kilobytes.
const MAX_PLIST_BYTES: usize = 256 * 1024;
/// Stack for parsing: the `plist` crate recurses once per nesting level, and the size cap
/// bounds the levels. Only the pages touched are ever committed.
const PARSE_STACK_BYTES: usize = 256 * 1024 * 1024;

/// A bundle's facts and the name of its program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleInfo {
    /// Identity and version.
    pub info: ExecutableInfo,
    /// File name of the program inside the bundle, never a path.
    pub executable: Option<String>,
}

fn parse(bytes: &[u8]) -> Option<BundleInfo> {
    let value = plist::Value::from_reader(Cursor::new(bytes)).ok()?;
    let dictionary = value.as_dictionary()?;
    let text = |key: &str| dictionary.get(key).and_then(plist::Value::as_string);
    let mut facts = Vec::new();
    push(
        &mut facts,
        FactField::Name,
        text("CFBundleDisplayName").or_else(|| text("CFBundleName")),
    );
    push(
        &mut facts,
        FactField::Identifier,
        text("CFBundleIdentifier"),
    );
    push(
        &mut facts,
        FactField::Version,
        text("CFBundleShortVersionString"),
    );
    push(&mut facts, FactField::Build, text("CFBundleVersion"));
    push(
        &mut facts,
        FactField::MinimumSystem,
        text("LSMinimumSystemVersion").or_else(|| text("MinimumOSVersion")),
    );
    push(&mut facts, FactField::TargetSystem, text("DTSDKName"));
    push(
        &mut facts,
        FactField::Copyright,
        text("NSHumanReadableCopyright"),
    );
    let executable = text("CFBundleExecutable")
        .filter(|name| !name.contains(['/', '\\', '\0']) && *name != "." && *name != "..")
        .map(str::to_owned);
    Some(BundleInfo {
        info: ExecutableInfo {
            format: "Application bundle".to_owned(),
            kind: None,
            architectures: Vec::new(),
            facts,
            signed: None,
        },
        executable,
    })
}

/// Reads an `Info.plist`.
///
/// # Errors
/// It is too large or not a property list with a dictionary at its root.
pub fn read_info_plist(bytes: &[u8]) -> Result<BundleInfo, ExecutableError> {
    if bytes.len() > MAX_PLIST_BYTES {
        return Err(ExecutableError::Unreadable);
    }
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(PARSE_STACK_BYTES)
            .spawn_scoped(scope, || parse(bytes))
            .ok()?
            .join()
            .ok()?
    })
    .ok_or(ExecutableError::Unreadable)
}
