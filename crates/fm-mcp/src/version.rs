//! Choosing the protocol version of a connection (task 0470).

use crate::error::McpError;
use crate::{LEGACY_VERSIONS, PROTOCOL_VERSION, SUPPORTED_VERSIONS};

/// The handshake version the server answered `initialize` with, when it is one of
/// [`LEGACY_VERSIONS`], or the refusal naming both sides.
///
/// # Errors
///
/// [`McpError::Version`] for any other answer.
pub fn negotiate(answered: &str) -> Result<&'static str, McpError> {
    LEGACY_VERSIONS
        .iter()
        .copied()
        .find(|version| *version == answered)
        .ok_or_else(|| McpError::Version(answered.to_owned(), LEGACY_VERSIONS.join(", ")))
}

/// What a server that lists the versions it supports (a `server/discover` result or an
/// `UnsupportedProtocolVersionError`) means for this client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Offer {
    /// It speaks the stateless revision: go on without a handshake.
    Modern,
    /// It speaks only versions with a handshake, one of which we know: use `initialize`.
    Legacy,
    /// Nothing in common; the server's list, for the message.
    None(Vec<String>),
}

pub(crate) fn judge(supported: &[String]) -> Offer {
    if supported.iter().any(|version| version == PROTOCOL_VERSION) {
        Offer::Modern
    } else if supported
        .iter()
        .any(|version| LEGACY_VERSIONS.contains(&version.as_str()))
    {
        Offer::Legacy
    } else {
        Offer::None(supported.to_vec())
    }
}

/// The refusal for a server whose supported versions share nothing with ours.
pub(crate) fn nothing_in_common(theirs: &[String]) -> McpError {
    McpError::Version(
        if theirs.is_empty() {
            "none".to_owned()
        } else {
            theirs.join(", ")
        },
        SUPPORTED_VERSIONS.join(", "),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(versions: &[&str]) -> Vec<String> {
        versions
            .iter()
            .map(|version| (*version).to_owned())
            .collect()
    }

    #[test]
    fn a_handshake_version_is_accepted_and_others_name_both_sides() {
        for version in LEGACY_VERSIONS {
            assert_eq!(negotiate(version), Ok(*version));
        }
        for other in ["1999-01-01", "none", "", "2025-06-18 ", "2026-07-28"] {
            assert_eq!(
                negotiate(other).unwrap_err(),
                McpError::Version(
                    other.to_owned(),
                    "2025-11-25, 2025-06-18, 2025-03-26, 2024-11-05".into()
                )
            );
        }
    }

    #[test]
    fn the_offered_version_is_the_newest_and_the_lists_agree() {
        assert_eq!(PROTOCOL_VERSION, SUPPORTED_VERSIONS[0]);
        assert_eq!(&SUPPORTED_VERSIONS[1..], LEGACY_VERSIONS);
    }

    #[test]
    fn a_servers_list_decides_the_era() {
        assert_eq!(judge(&list(&["2026-07-28", "2025-11-25"])), Offer::Modern);
        assert_eq!(judge(&list(&["2025-11-25", "2025-03-26"])), Offer::Legacy);
        assert_eq!(
            judge(&list(&["2030-01-01"])),
            Offer::None(list(&["2030-01-01"]))
        );
        assert_eq!(judge(&[]), Offer::None(Vec::new()));
        let message = nothing_in_common(&list(&["2030-01-01"])).to_string();
        assert!(
            message.contains("2030-01-01") && message.contains("2026-07-28"),
            "{message}"
        );
    }
}
