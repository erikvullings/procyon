//! Extended attributes of a copied local entry (task 0494).
//!
//! Finder tags, the quarantine flag and the Finder comment are extended attributes on macOS;
//! on Linux the same mechanism also holds POSIX ACLs (`system.posix_acl_*`), file capabilities
//! and SELinux labels. A copy made by reading and writing bytes carries none of them unless they
//! are copied here. Windows alternate data streams and macOS ACLs are not extended attributes
//! and are not carried (they need platform calls the workspace's no-`unsafe` rule rules out).

use std::path::Path;

/// One attribute that could not be copied, with the reason.
#[derive(Debug)]
pub(crate) struct SkippedAttribute {
    pub(crate) name: String,
    pub(crate) error: std::io::Error,
}

/// Copies every extended attribute of `source` onto `destination`. An attribute the destination
/// refuses (a filesystem without them, a label only root may set) is returned, not fatal: the
/// copy is complete without it. Listing the source's attributes failing means it has none to
/// offer, which is the same as having none.
#[cfg(unix)]
pub(crate) fn copy_extended_attributes(source: &Path, destination: &Path) -> Vec<SkippedAttribute> {
    let Ok(names) = xattr::list(source) else {
        return Vec::new();
    };
    let mut skipped = Vec::new();
    for name in names {
        let copied = xattr::get(source, &name).and_then(|value| match value {
            Some(value) => xattr::set(destination, &name, &value),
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
    _destination: &Path,
) -> Vec<SkippedAttribute> {
    Vec::new()
}

/// Copies the attributes and logs each one that was left behind.
pub(crate) fn copy_and_report(source: &Path, destination: &Path) {
    for skipped in copy_extended_attributes(source, destination) {
        tracing::warn!(
            attribute = %skipped.name,
            destination = %destination.display(),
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
        let skipped = copy_extended_attributes(&source, &copy);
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
        assert!(copy_extended_attributes(&source, &copy).is_empty());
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
        let skipped = copy_extended_attributes(&source, &root.path().join("missing"));
        assert!(skipped.iter().any(|skip| skip.name == "user.procyon.tag"));
    }
}
