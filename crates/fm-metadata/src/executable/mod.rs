//! What an executable or application package is (task 0520): PE, ELF and Mach-O headers, a
//! macOS bundle's `Info.plist` and an Android package's manifest.
//!
//! Everything works on bounded in-memory input; nothing is loaded or run.

mod axml;
mod binary;
mod plist_info;
#[cfg(test)]
mod tests;

pub use axml::read_android_manifest;
pub use binary::{is_executable_magic, read_binary};
pub use plist_info::{BundleInfo, read_info_plist};

/// Most sections listed per architecture.
const MAX_SECTIONS: usize = 100;
/// Longest string taken from a file.
const MAX_TEXT: usize = 512;

/// One named fact; the viewer translates the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FactField {
    /// Product or application name.
    Name,
    /// Bundle identifier or package name.
    Identifier,
    /// Version shown to people.
    Version,
    /// Build number or version code.
    Build,
    /// Publisher.
    Company,
    /// What the file says it is.
    Description,
    /// Copyright line.
    Copyright,
    /// Oldest system it runs on.
    MinimumSystem,
    /// System version it was built for.
    TargetSystem,
    /// Windows subsystem.
    Subsystem,
}

/// A section of a binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    /// Name.
    pub name: String,
    /// Size in bytes.
    pub size: u64,
}

/// One architecture's image; a universal binary has several.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Architecture {
    /// Processor name.
    pub name: String,
    /// 32 or 64.
    pub bits: u8,
    /// Entry point address, when it has one.
    pub entry: Option<u64>,
    /// Whether a code signature is embedded; unknown for formats without one. The signature is
    /// not verified.
    pub signed: Option<bool>,
    /// Sections, in file order.
    pub sections: Vec<Section>,
}

/// What is known about an executable or package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutableInfo {
    /// Such as `PE32+`, `ELF 64-bit` or `Android package`.
    pub format: String,
    /// Such as `executable` or `library`.
    pub kind: Option<BinaryKind>,
    /// The images it holds.
    pub architectures: Vec<Architecture>,
    /// Version and identity facts.
    pub facts: Vec<(FactField, String)>,
    /// Whether the package is signed, where that is a property of the whole. Not verified.
    pub signed: Option<bool>,
}

/// What a binary is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryKind {
    /// A program.
    Executable,
    /// A shared library or plug-in.
    Library,
    /// An object file.
    Object,
}

/// Why a file could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ExecutableError {
    /// Not one of the known formats, or damaged.
    #[error("this file is not a readable executable or application package")]
    Unreadable,
}

/// A string from a file: without control characters, trimmed and bounded.
fn clean(text: &str) -> Option<String> {
    let cleaned: String = text
        .chars()
        .filter(|character| !character.is_control())
        .take(MAX_TEXT)
        .collect();
    let cleaned = cleaned.trim();
    (!cleaned.is_empty()).then(|| cleaned.to_owned())
}

fn push(facts: &mut Vec<(FactField, String)>, field: FactField, value: Option<&str>) {
    if let Some(value) = value.and_then(clean) {
        facts.push((field, value));
    }
}
