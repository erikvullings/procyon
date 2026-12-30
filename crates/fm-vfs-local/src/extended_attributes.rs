//! Extended attributes of a copied local entry (task 0494).
//!
//! Finder tags, the quarantine flag and the Finder comment are extended attributes on macOS;
//! on Linux the same mechanism also holds POSIX ACLs (`system.posix_acl_*`), file capabilities
//! and SELinux labels. A copy made by reading and writing bytes carries none of them unless they
//! are copied here. Windows alternate data streams and macOS ACLs are not extended attributes;
//! see [`crate::carry`].

use std::fs::File;
use std::path::Path;

#[cfg(unix)]
use xattr::FileExt as _;

/// One attribute that could not be copied, with the reason.
#[derive(Debug)]
pub(crate) struct SkippedAttribute {
    pub(crate) name: String,
    pub(crate) error: std::io::Error,
}

/// The names of the source's attributes; none where its filesystem has no such thing. Any other
/// failure to list them is a loss: there may well be some.
#[cfg(unix)]
fn source_names(source: &Path) -> Result<Vec<std::ffi::OsString>, SkippedAttribute> {
    match xattr::list(source) {
        Ok(names) => Ok(names.collect()),
        Err(error) if unsupported(&error) => Ok(Vec::new()),
        Err(error) => Err(SkippedAttribute {
            name: "names".into(),
            error,
        }),
    }
}

#[cfg(unix)]
fn unsupported(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::Unsupported
        || error
            .raw_os_error()
            .is_some_and(|code| code == libc::ENOTSUP || code == libc::EOPNOTSUPP)
}

/// Copies every extended attribute of `source` onto the open `destination`. An attribute the
/// destination refuses (a filesystem without them, a label only root may set) is returned, not
/// fatal: the copy is complete without it.
#[cfg(unix)]
pub(crate) fn copy_extended_attributes(source: &Path, destination: &File) -> Vec<SkippedAttribute> {
    let names = match source_names(source) {
        Ok(names) => names,
        Err(skipped) => return vec![skipped],
    };
    let mut skipped = Vec::new();
    for name in names {
        let copied = xattr::get(source, &name).and_then(|value| match value {
            Some(value) => destination.set_xattr(&name, &value),
            None => Ok(()),
        });
        if let Err(error) = copied {
            skipped.push(SkippedAttribute {
                name: name.to_string_lossy().into_owned(),
                error,
            });
        }
    }
    skipped
}

/// Windows has no extended attributes to copy here.
#[cfg(not(unix))]
pub(crate) fn copy_extended_attributes(
    _source: &Path,
    _destination: &File,
) -> Vec<SkippedAttribute> {
    Vec::new()
}

/// Copies the attributes of `source` that `destination` does not already hold, and returns
/// those it cannot be given.
#[cfg(unix)]
pub(crate) fn complete_extended_attributes(
    source: &Path,
    destination: &File,
) -> Vec<SkippedAttribute> {
    let names = match source_names(source) {
        Ok(names) => names,
        Err(skipped) => return vec![skipped],
    };
    names
        .into_iter()
        .filter_map(|name| {
            let carried = xattr::get(source, &name).and_then(|value| match value {
                Some(value)
                    if destination.get_xattr(&name).ok().flatten().as_ref() != Some(&value) =>
                {
                    destination.set_xattr(&name, &value)
                }
                _ => Ok(()),
            });
            carried.err().map(|error| SkippedAttribute {
                name: name.to_string_lossy().into_owned(),
                error,
            })
        })
        .collect()
}

/// Copies the attributes and logs each one that was left behind. `path` names `destination`.
pub(crate) fn copy_and_report(source: &Path, destination: &File, path: &Path) {
    for skipped in copy_extended_attributes(source, destination) {
        tracing::warn!(
            attribute = %skipped.name,
            destination = %path.display(),
            error = %skipped.error,
            "an extended attribute was not carried over to the copy"
        );
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// Whether this filesystem accepts user attributes at all (some temp dirs do not).
    fn supported(path: &Path) -> bool {
        xattr::set(path, "user.procyon.probe", b"1").is_ok()
    }

    #[test]
    fn attributes_follow_the_copy() {
        let root = tempfile::tempdir().expect("temp dir");
        let source = root.path().join("a");
        let copy = root.path().join("b");
        std::fs::write(&source, b"x").unwrap();
        std::fs::write(&copy, b"x").unwrap();
        if !supported(&source) {
            return;
        }
        xattr::set(&source, "user.procyon.tag", b"red").unwrap();
        let skipped = copy_extended_attributes(&source, &File::open(&copy).unwrap());
        assert!(skipped.is_empty(), "{skipped:?}");
        assert_eq!(
            xattr::get(&copy, "user.procyon.tag").unwrap().as_deref(),
            Some(&b"red"[..])
        );
    }

    #[test]
    fn a_source_without_attributes_copies_nothing() {
        let root = tempfile::tempdir().expect("temp dir");
        let source = root.path().join("a");
        let copy = root.path().join("b");
        std::fs::write(&source, b"x").unwrap();
        std::fs::write(&copy, b"x").unwrap();
        assert!(copy_extended_attributes(&source, &File::open(&copy).unwrap()).is_empty());
    }

    #[test]
    fn an_attribute_the_destination_refuses_is_reported_not_fatal() {
        let root = tempfile::tempdir().expect("temp dir");
        let source = root.path().join("a");
        std::fs::write(&source, b"x").unwrap();
        if !supported(&source) {
            return;
        }
        xattr::set(&source, "user.procyon.tag", b"red").unwrap();
        // A device takes no user attributes.
        let device = File::open("/dev/null").unwrap();
        let skipped = copy_extended_attributes(&source, &device);
        assert!(skipped.iter().any(|skip| skip.name == "user.procyon.tag"));
    }

    #[test]
    fn attributes_that_cannot_be_listed_are_reported() {
        let root = tempfile::tempdir().expect("temp dir");
        let copy = root.path().join("b");
        std::fs::write(&copy, b"x").unwrap();
        let destination = File::open(&copy).unwrap();
        let skipped = copy_extended_attributes(&root.path().join("missing"), &destination);
        assert_eq!(skipped.len(), 1, "{skipped:?}");
    }
}
