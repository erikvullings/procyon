//! A macOS or iOS bundle's `Info.plist`, XML or binary.

use std::io::Cursor;

use plist::stream::{Event, Reader};

use super::{ExecutableError, ExecutableInfo, FactField, push};

/// Largest property list read. Real ones are a few kilobytes.
const MAX_PLIST_BYTES: usize = 256 * 1024;
/// A binary property list may refer to one object many times over, so what it expands to is
/// capped, not only its size: events, nesting and bytes of text and data.
const MAX_EVENTS: usize = 100_000;
const MAX_DEPTH: usize = 64;
const MAX_VALUE_BYTES: usize = 4 * 1024 * 1024;

/// A bundle's facts and the name of its program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleInfo {
    /// Identity and version.
    pub info: ExecutableInfo,
    /// File name of the program inside the bundle, never a path.
    pub executable: Option<String>,
}

/// The property list as a value, or `None` when it is damaged or expands beyond the caps.
fn bounded_value(bytes: &[u8]) -> Option<plist::Value> {
    let (mut events, mut depth, mut size, mut exceeded) = (0, 0_usize, 0, false);
    let stream = Reader::new(Cursor::new(bytes)).take_while(|event| {
        events += 1;
        match event {
            Ok(Event::StartArray(_) | Event::StartDictionary(_)) => depth += 1,
            Ok(Event::EndCollection) => depth = depth.saturating_sub(1),
            Ok(Event::String(text)) => size += text.len(),
            Ok(Event::Data(data)) => size += data.len(),
            _ => {}
        }
        exceeded = events > MAX_EVENTS || depth > MAX_DEPTH || size > MAX_VALUE_BYTES;
        !exceeded
    });
    let value = plist::Value::from_events(stream).ok();
    value.filter(|_| !exceeded)
}

fn parse(bytes: &[u8]) -> Option<BundleInfo> {
    let value = bounded_value(bytes)?;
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
    parse(bytes).ok_or(ExecutableError::Unreadable)
}
